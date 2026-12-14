// JavaScript for Nest.
//
// Nest runs classic <script> blocks with QuickJS, a small C JavaScript engine.
// The host object gives scripts a small part of the browser API: document
// title, element text, document.write, console, timers and storage. It is not
// a browser: there is no fetch, WebSocket, full DOM or CSS object model.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Context, Runtime};
use serde::Deserialize;
use serde_json::json;

use crate::html::Document;

const MEMORY_LIMIT: usize = 32 * 1024 * 1024;
const MAX_STACK: usize = 512 * 1024;
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(2);
const TOTAL_EVAL: Duration = Duration::from_secs(8);
const TOTAL_NETWORK: Duration = Duration::from_secs(12);
const MAX_SCRIPTS: usize = 6;
const MAX_SCRIPT_BYTES: usize = 1_500_000;
const MAX_TOTAL_SCRIPT_BYTES: usize = 4_000_000;
const MAX_ERRORS: usize = 20;
const MAX_LOGS: usize = 50;
const MAX_TEXT: usize = 2000;

/// What the scripts did on one page load.
#[derive(Default, Debug, Clone)]
pub struct Report {
    pub ran: usize,
    pub failed: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
    pub logs: Vec<String>,
    pub elapsed_ms: u128,
}

struct Prepared {
    code: String,
    label: String,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    #[serde(default)]
    title: String,
    #[serde(default)]
    logs: Vec<String>,
    #[serde(default)]
    errors: Vec<String>,
    #[serde(default)]
    writes: Vec<String>,
    #[serde(default, rename = "bodyHTML")]
    body_html: Option<String>,
    #[serde(default)]
    body_text: Option<String>,
    #[serde(default)]
    changes: BTreeMap<String, Change>,
}

#[derive(Default, Deserialize)]
struct Change {
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    html: Option<String>,
}

/// Run the scripts in document order. A script error stops that script and
/// does not stop the next one, as in a browser.
pub fn run(document: &mut Document, base_url: &str, viewport: (i32, i32)) -> Report {
    let start = Instant::now();
    let mut report = Report::default();
    let scripts = std::mem::take(&mut document.scripts);
    if scripts.is_empty() {
        return report;
    }

    let agent = crate::http_agent(10);
    let mut prepared = Vec::new();
    let mut total_bytes = 0usize;
    let mut module_skips = 0usize;
    let mut limit_skips = 0usize;

    for (number, script) in scripts.iter().enumerate() {
        if script.module {
            report.skipped += 1;
            module_skips += 1;
            continue;
        }
        if prepared.len() >= MAX_SCRIPTS || start.elapsed() >= TOTAL_NETWORK {
            report.skipped += 1;
            limit_skips += 1;
            continue;
        }

        let (code, label) = if let Some(src) = &script.src {
            match load_script(&agent, base_url, src) {
                Ok(code) => (code, src.clone()),
                Err(error) => {
                    report.failed += 1;
                    push_error(&mut report, format!("{src}: {error}"));
                    continue;
                }
            }
        } else {
            (script.code.clone(), format!("inline script {}", number + 1))
        };

        if code.trim().is_empty() {
            report.skipped += 1;
            continue;
        }
        if code.len() > MAX_SCRIPT_BYTES {
            report.skipped += 1;
            limit_skips += 1;
            continue;
        }
        if total_bytes + code.len() > MAX_TOTAL_SCRIPT_BYTES {
            report.skipped += 1;
            limit_skips += 1;
            continue;
        }

        total_bytes += code.len();
        prepared.push(Prepared { code, label });
    }

    if report.skipped > 0 {
        let reason = match (module_skips, limit_skips) {
            (0, _) => "over the count, size or time limit".to_owned(),
            (_, 0) => "module imports are not supported".to_owned(),
            (modules, limit) => format!(
                "{modules} module imports and {limit} over the count, size or time limit"
            ),
        };
        let skipped = report.skipped;
        push_error(
            &mut report,
            format!("Nest skipped {skipped} script(s): {reason}."),
        );
    }

    if prepared.is_empty() {
        report.elapsed_ms = start.elapsed().as_millis();
        return report;
    }

    let script_count = prepared.len();
    let deadline = Arc::new(Mutex::new(Instant::now() + Duration::from_secs(3600)));
    let interrupt_deadline = deadline.clone();

    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            report.failed += script_count;
            push_error(&mut report, format!("cannot start JavaScript: {error}"));
            report.elapsed_ms = start.elapsed().as_millis();
            return report;
        }
    };
    runtime.set_memory_limit(MEMORY_LIMIT);
    runtime.set_max_stack_size(MAX_STACK);
    runtime.set_gc_threshold(8 * 1024 * 1024);
    runtime.set_interrupt_handler(Some(Box::new(move || {
        interrupt_deadline
            .lock()
            .map(|deadline| Instant::now() >= *deadline)
            .unwrap_or(true)
    })));

    let context = match Context::full(&runtime) {
        Ok(context) => context,
        Err(error) => {
            report.failed += script_count;
            push_error(&mut report, format!("cannot start JavaScript: {error}"));
            report.elapsed_ms = start.elapsed().as_millis();
            return report;
        }
    };

    let body = document.body();
    let body_text = body.map(|node| node.text_content()).unwrap_or_default();
    let body_html = body.map(|node| node.inner_html()).unwrap_or_default();
    let elements = document
        .id_contents()
        .into_iter()
        .map(|(id, tag, text, html)| json!({"id": id, "tag": tag, "text": text, "html": html}))
        .collect::<Vec<_>>();
    let config = json!({
        "title": document.title.clone(),
        "url": base_url,
        "width": viewport.0,
        "height": viewport.1,
        "body": {"text": body_text, "html": body_html},
        "elements": elements,
        "location": location_json(base_url),
    });
    let prelude = PRELUDE.replace("__NEST_CONFIG__", &config.to_string());

    let outcome = context.with(|ctx| -> Result<Output, String> {
        set_deadline(&deadline, Instant::now() + Duration::from_secs(5));
        eval_js(&ctx, &prelude).map_err(|error| format!("cannot start the script host: {error}"))?;

        let eval_start = Instant::now();
        for (index, script) in prepared.iter().enumerate() {
            let now = Instant::now();
            if now >= start + TOTAL_NETWORK + TOTAL_EVAL || eval_start.elapsed() >= TOTAL_EVAL {
                let left = prepared.len() - index;
                report.skipped += left;
                push_error(
                    &mut report,
                    format!("Nest skipped {left} script(s): the JavaScript time budget ended."),
                );
                break;
            }

            let script_deadline = (now + SCRIPT_TIMEOUT).min(start + TOTAL_NETWORK + TOTAL_EVAL);
            set_deadline(&deadline, script_deadline);
            match eval_js(&ctx, &script.code) {
                Ok(()) => report.ran += 1,
                Err(error) => {
                    report.failed += 1;
                    push_error(&mut report, format!("{}: {error}", script.label));
                }
            }
        }

        // Let the page see its load events and run a small number of timers.
        set_deadline(&deadline, Instant::now() + Duration::from_secs(2));
        if let Err(error) = eval_js(&ctx, "__nest.start()") {
            push_error(&mut report, format!("load events: {error}"));
        }

        set_deadline(&deadline, Instant::now() + Duration::from_secs(2));
        if let Err(error) = eval_js(&ctx, "__nest.finalize()") {
            push_error(&mut report, format!("script output: {error}"));
        }

        set_deadline(&deadline, Instant::now() + Duration::from_secs(2));
        read_output(&ctx)
    });

    drop(context);
    drop(runtime);

    match outcome {
        Ok(output) => {
            for error in output.errors {
                push_error(&mut report, error);
            }
            for log in output.logs {
                if report.logs.len() < MAX_LOGS {
                    report.logs.push(log);
                }
            }

            if let Some(text) = output.body_text {
                document.set_body_text(&text);
            }
            if let Some(html) = output.body_html {
                document.set_body_html(&html);
            }
            for write in &output.writes {
                document.append_html(write);
            }
            for (id, change) in output.changes {
                if let Some(text) = change.text {
                    document.set_node_text(&id, &text);
                } else if let Some(html) = change.html {
                    document.set_node_html(&id, &html);
                }
            }

            let title = output.title.trim();
            if !title.is_empty() {
                document.title = title.chars().take(300).collect();
            }
        }
        Err(error) => {
            let missing = script_count.saturating_sub(report.ran + report.failed);
            report.failed += missing;
            push_error(&mut report, error);
        }
    }

    report.elapsed_ms = start.elapsed().as_millis();
    report
}

fn set_deadline(deadline: &Mutex<Instant>, at: Instant) {
    if let Ok(mut value) = deadline.lock() {
        *value = at;
    }
}

fn eval_js(ctx: &rquickjs::Ctx<'_>, code: &str) -> Result<(), String> {
    match ctx
        .eval::<(), _>(code.as_bytes().to_vec())
        .catch(ctx)
    {
        Ok(()) => Ok(()),
        Err(error) => Err(short(&format!("{error}"), MAX_TEXT)),
    }
}

fn read_output(ctx: &rquickjs::Ctx<'_>) -> Result<Output, String> {
    let text = ctx
        .eval::<String, _>(
            r#"JSON.stringify({
                title: __nest.title,
                logs: __nest.logs,
                errors: __nest.errors,
                writes: __nest.writes,
                bodyHTML: __nest.bodyHTML,
                bodyText: __nest.bodyText,
                changes: __nest.changes
            })"#
            .as_bytes()
            .to_vec(),
        )
        .catch(ctx)
        .map_err(|error| format!("cannot read the script result: {error}"))?;

    serde_json::from_str(&text).map_err(|error| format!("cannot read the script result: {error}"))
}

fn load_script(agent: &ureq::Agent, base_url: &str, src: &str) -> Result<String, String> {
    let base = url::Url::parse(base_url)
        .map_err(|_| "the page URL is not a full URL".to_owned())?;
    let url = base
        .join(src)
        .map_err(|error| format!("bad script URL: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(format!("unsupported script URL scheme: {}", url.scheme()));
    }

    let (bytes, _status) = crate::fetch_bytes(agent, url.as_str(), MAX_SCRIPT_BYTES)?;
    if bytes.len() >= MAX_SCRIPT_BYTES {
        return Err(format!("script is larger than {} KB", MAX_SCRIPT_BYTES / 1024));
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn location_json(base_url: &str) -> serde_json::Value {
    let Ok(url) = url::Url::parse(base_url) else {
        return json!({
            "href": base_url, "protocol": "", "host": "", "hostname": "",
            "port": "", "pathname": "", "search": "", "hash": "", "origin": ""
        });
    };

    let host = match (url.host_str(), url.port()) {
        (Some(host), Some(port)) => format!("{host}:{port}"),
        (Some(host), None) => host.to_owned(),
        _ => String::new(),
    };
    json!({
        "href": url.as_str(),
        "protocol": format!("{}:", url.scheme()),
        "host": host,
        "hostname": url.host_str().unwrap_or(""),
        "port": url.port().map(|port| port.to_string()).unwrap_or_default(),
        "pathname": url.path(),
        "search": url.query().map(|query| format!("?{query}")).unwrap_or_default(),
        "hash": url.fragment().map(|hash| format!("#{hash}")).unwrap_or_default(),
        "origin": url.origin().ascii_serialization(),
    })
}

fn push_error(report: &mut Report, message: String) {
    if report.errors.len() >= MAX_ERRORS {
        return;
    }
    report.errors.push(short(&message.replace(['\n', '\r'], " "), MAX_TEXT));
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max).collect();
        out.push('…');
        out
    }
}

/// The part of a browser that scripts can use. It is deliberately small.
const PRELUDE: &str = r##"(function (cfg) {
  "use strict";

  var state = {
    title: String(cfg.title || ""),
    logs: [],
    errors: [],
    writes: [],
    changes: Object.create(null),
    bodyHTML: null,
    bodyText: null,
    timers: [],
    rafs: [],
    micros: [],
    listeners: Object.create(null)
  };
  var totalWrites = 0;
  var elements = Object.create(null);
  var body;
  var head;
  var htmlNode;
  var document;

  function short(value, max) {
    value = String(value);
    return value.length > max ? value.slice(0, max) + "…" : value;
  }

  function recordError(error) {
    if (state.errors.length >= 20) return;
    var text;
    try {
      text = error && error.stack ? String(error.stack) : String(error);
    } catch (ignored) {
      text = "JavaScript error";
    }
    state.errors.push(short(text, 2000));
  }

  function pushLog(args) {
    if (state.logs.length >= 200) return;
    var parts = [];
    for (var i = 0; i < args.length; i++) {
      try {
        parts.push(String(args[i]));
      } catch (ignored) {
        parts.push("[object]");
      }
    }
    state.logs.push(short(parts.join(" "), 2000));
  }

  function setChange(id, value) {
    if (!(id in state.changes) && Object.keys(state.changes).length >= 200) return;
    state.changes[id] = value;
  }

  function escapeText(value) {
    return String(value)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
  }

  function escapeAttr(value) {
    return escapeText(value).replace(/"/g, "&quot;");
  }

  function textOf(node) {
    if (!node) return "";
    if (node.nodeType === 3) return String(node.textContent || node.data || "");
    if (node._text) return String(node._text);
    var out = "";
    var children = node.children || [];
    for (var i = 0; i < children.length; i++) out += textOf(children[i]);
    return out;
  }

  function serialize(node) {
    if (!node) return "";
    if (node.nodeType === 3) return escapeText(textOf(node));
    var tag = String(node.tagName || "div").toLowerCase();
    var attrs = "";
    var id = node.id || "";
    if (id) attrs += ' id="' + escapeAttr(id) + '"';
    var className = node.className || "";
    if (className) attrs += ' class="' + escapeAttr(className) + '"';
    var inner = node._html || "";
    if (!inner && node._text) inner = escapeText(node._text);
    var children = node.children || [];
    for (var i = 0; i < children.length; i++) inner += serialize(children[i]);
    return "<" + tag + attrs + ">" + inner + "</" + tag + ">";
  }

  function Element(tag, id, kind) {
    this.tagName = String(tag || "div").toUpperCase();
    this.nodeName = this.tagName;
    this.nodeType = 1;
    this._id = id || "";
    this._dirty = false;
    this.className = "";
    this.classList = {
      add: function () {},
      remove: function () {},
      toggle: function () {},
      contains: function () { return false; },
      replace: function () {}
    };
    this.style = {};
    this.dataset = {};
    this.children = [];
    this.childNodes = [];
    this.parentNode = null;
    this._kind = kind || "element";
    this._text = "";
    this._html = "";
    this.clientWidth = cfg.width || 0;
    this.clientHeight = 0;
    this.offsetWidth = cfg.width || 0;
    this.offsetHeight = 0;
    this.scrollTop = 0;
    this.scrollLeft = 0;
  }

  Object.defineProperty(Element.prototype, "id", {
    get: function () { return this._id || ""; },
    set: function (value) {
      var next = String(value || "");
      if (this._id) delete elements[this._id];
      this._id = next;
      if (next) elements[next] = this;
    }
  });

  Element.prototype.appendChild = function (child) {
    if (!child) return child;
    if (child.__fragment) {
      var nodes = (child.children || []).slice();
      child.children = [];
      for (var i = 0; i < nodes.length; i++) this.appendChild(nodes[i]);
      return child;
    }
    var parent = this;
    while (parent) {
      if (parent === child) return child;
      parent = parent.parentNode;
    }
    this.children.push(child);
    this.childNodes.push(child);
    child.parentNode = this;
    this._dirty = true;
    return child;
  };

  Element.prototype.insertBefore = function (child) {
    return this.appendChild(child);
  };

  Element.prototype.append = function () {
    for (var i = 0; i < arguments.length; i++) this.appendChild(arguments[i]);
  };

  Element.prototype.removeChild = function (child) {
    for (var i = 0; i < this.children.length; i++) {
      if (this.children[i] === child) {
        this.children.splice(i, 1);
        this.childNodes.splice(i, 1);
        child.parentNode = null;
        this._dirty = true;
        break;
      }
    }
    return child;
  };

  Element.prototype.remove = function () {
    if (this.parentNode) this.parentNode.removeChild(this);
  };

  Element.prototype.contains = function (other) {
    return other === this;
  };

  Element.prototype.setAttribute = function (name, value) {
    name = String(name);
    if (name === "id") this.id = value;
    else if (name === "class") this.className = String(value);
    else if (name === "style") this.style.cssText = String(value);
    else this[name] = String(value);
  };

  Element.prototype.getAttribute = function (name) {
    name = String(name);
    if (name === "id") return this.id || null;
    if (name === "class") return this.className || null;
    if (name === "style") return this.style.cssText || null;
    return this[name] === undefined ? null : String(this[name]);
  };

  Element.prototype.removeAttribute = function (name) {
    name = String(name);
    if (name === "id") this.id = "";
    else if (name === "class") this.className = "";
    else delete this[name];
  };

  Element.prototype.addEventListener = function () {};
  Element.prototype.removeEventListener = function () {};
  Element.prototype.dispatchEvent = function () { return true; };
  Element.prototype.querySelector = function (selector) { return query(selector); };
  Element.prototype.querySelectorAll = function () { return []; };
  Element.prototype.getBoundingClientRect = function () {
    return { x: 0, y: 0, top: 0, left: 0, right: cfg.width, bottom: 0, width: cfg.width, height: 0 };
  };
  Element.prototype.focus = function () {};
  Element.prototype.blur = function () {};
  Element.prototype.click = function () {};
  Element.prototype.scrollTo = function () {};

  Element.prototype._sync = function () {
    this._dirty = false;
    var inner = this._html || "";
    if (!inner && this._text) inner = escapeText(this._text);
    for (var i = 0; i < this.children.length; i++) inner += serialize(this.children[i]);
    if (this._kind === "body") {
      state.bodyText = null;
      state.bodyHTML = short(inner, 500000);
    } else if (this.id) {
      setChange(this.id, { html: short(inner, 200000) });
    }
  };

  Object.defineProperty(Element.prototype, "textContent", {
    get: function () {
      return this._text ? String(this._text) : textOf(this);
    },
    set: function (value) {
      this._text = String(value);
      this._html = "";
      this.children = [];
      this.childNodes = [];
      if (this._kind === "body") {
        state.bodyHTML = null;
        state.bodyText = short(this._text, 500000);
      } else if (this.id) {
        setChange(this.id, { text: short(this._text, 200000) });
      }
    }
  });

  Object.defineProperty(Element.prototype, "innerHTML", {
    get: function () {
      if (this._html) return String(this._html);
      var out = this._text ? escapeText(this._text) : "";
      for (var i = 0; i < this.children.length; i++) out += serialize(this.children[i]);
      return out;
    },
    set: function (value) {
      this._html = short(String(value), this._kind === "body" ? 500000 : 200000);
      this._text = "";
      this.children = [];
      this.childNodes = [];
      if (this._kind === "body") {
        state.bodyText = null;
        state.bodyHTML = this._html;
      } else if (this.id) {
        setChange(this.id, { html: this._html });
      }
    }
  });

  Object.defineProperty(Element.prototype, "outerHTML", {
    get: function () { return serialize(this); },
    set: function () {}
  });

  Object.defineProperty(Element.prototype, "firstChild", {
    get: function () { return this.children.length ? this.children[0] : null; }
  });
  Object.defineProperty(Element.prototype, "lastChild", {
    get: function () { return this.children.length ? this.children[this.children.length - 1] : null; }
  });
  Object.defineProperty(Element.prototype, "nextSibling", { get: function () { return null; } });
  Object.defineProperty(Element.prototype, "previousSibling", { get: function () { return null; } });

  function query(selector) {
    if (typeof selector !== "string") return null;
    selector = selector.trim();
    if (selector === "body") return body;
    if (selector === "html") return htmlNode;
    if (selector.charAt(0) === "#") return elements[selector.slice(1)] || null;
    var match = selector.match(/^([a-zA-Z0-9_-]+)?#([^.#\s]+)$/);
    if (match && match[2]) return elements[match[2]] || null;
    return null;
  }

  function addListener(type, fn) {
    if (typeof fn !== "function") return;
    type = String(type);
    if (!state.listeners[type]) state.listeners[type] = [];
    if (state.listeners[type].length < 100) state.listeners[type].push(fn);
  }

  function fire(type) {
    var list = state.listeners[type] || [];
    state.listeners[type] = [];
    var event = {
      type: type,
      target: document,
      currentTarget: document,
      preventDefault: function () {},
      stopPropagation: function () {}
    };
    for (var i = 0; i < list.length; i++) {
      try {
        list[i].call(globalThis, event);
      } catch (error) {
        recordError(error);
      }
    }
  }

  var timerId = 0;
  var timerMap = Object.create(null);

  function addTimer(fn, delay, repeat, args) {
    if (typeof fn !== "function") return 0;
    var id = ++timerId;
    var task = { id: id, fn: fn, args: args || [], repeat: !!repeat };
    timerMap[id] = task;
    state.timers.push(task);
    return id;
  }

  function clearTimer(id) {
    delete timerMap[id];
  }

  function drain(rounds) {
    var count = 0;
    while (count < rounds) {
      count++;
      var tasks = [];
      if (state.micros.length) tasks = tasks.concat(state.micros.splice(0));
      if (state.timers.length) tasks = tasks.concat(state.timers.splice(0));
      if (state.rafs.length) tasks = tasks.concat(state.rafs.splice(0));
      if (!tasks.length) break;
      for (var i = 0; i < tasks.length && i < 200; i++) {
        var task = tasks[i];
        try {
          if (task.repeat && timerMap[task.id]) state.timers.push(task);
          task.fn.apply(globalThis, task.args || []);
        } catch (error) {
          recordError(error);
        }
      }
    }
  }

  function addWrite(value) {
    var text = String(value);
    if (state.writes.length >= 1000) return;
    if (totalWrites + text.length > 200000) return;
    totalWrites += text.length;
    state.writes.push(text);
  }

  function makeStorage() {
    var data = Object.create(null);
    return {
      getItem: function (key) {
        key = String(key);
        return Object.prototype.hasOwnProperty.call(data, key) ? data[key] : null;
      },
      setItem: function (key, value) {
        data[String(key)] = String(value);
      },
      removeItem: function (key) {
        delete data[String(key)];
      },
      clear: function () {
        data = Object.create(null);
      },
      key: function (index) {
        var keys = Object.keys(data);
        return keys[index] || null;
      },
      get length() {
        return Object.keys(data).length;
      }
    };
  }

  var B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

  function btoa(input) {
    var text = String(input);
    var out = "";
    var i = 0;
    while (i < text.length) {
      var a = text.charCodeAt(i++) & 255;
      var hasB = i < text.length;
      var b = hasB ? text.charCodeAt(i++) & 255 : 0;
      var hasC = i < text.length;
      var c = hasC ? text.charCodeAt(i++) & 255 : 0;
      var triple = (a << 16) | (b << 8) | c;
      out += B64.charAt((triple >> 18) & 63);
      out += B64.charAt((triple >> 12) & 63);
      out += hasB ? B64.charAt((triple >> 6) & 63) : "=";
      out += hasC ? B64.charAt(triple & 63) : "=";
    }
    return out;
  }

  function atob(input) {
    var text = String(input).replace(/[^A-Za-z0-9+/=]/g, "");
    var out = "";
    var i = 0;
    while (i < text.length) {
      var a = B64.indexOf(text.charAt(i++));
      var b = B64.indexOf(text.charAt(i++));
      var c = B64.indexOf(text.charAt(i++));
      var d = B64.indexOf(text.charAt(i++));
      if (a < 0 || b < 0) break;
      var triple = (a << 18) | (b << 12) | ((c & 63) << 6) | (d & 63);
      out += String.fromCharCode((triple >> 16) & 255);
      if (c !== 64 && c >= 0) out += String.fromCharCode((triple >> 8) & 255);
      if (d !== 64 && d >= 0) out += String.fromCharCode(triple & 255);
    }
    return out;
  }

  body = new Element("body", "", "body");
  body._text = String((cfg.body && cfg.body.text) || "");
  body._html = String((cfg.body && cfg.body.html) || "");
  head = new Element("head");
  htmlNode = new Element("html");
  htmlNode.appendChild(head);
  htmlNode.appendChild(body);

  for (var idIndex = 0; idIndex < cfg.elements.length; idIndex++) {
    var item = cfg.elements[idIndex];
    var element = new Element(item.tag || "div", item.id);
    element._text = String(item.text || "");
    element._html = String(item.html || "");
    elements[item.id] = element;
  }

  document = {
    nodeType: 9,
    URL: cfg.url,
    documentURI: cfg.url,
    readyState: "loading",
    hidden: false,
    visibilityState: "visible",
    characterSet: "UTF-8",
    contentType: "text/html",
    cookie: "",
    referrer: "",
    documentElement: htmlNode,
    head: head,
    body: body,
    defaultView: globalThis,
    createElement: function (tag) { return new Element(tag); },
    createElementNS: function (namespace, tag) { return new Element(tag); },
    createTextNode: function (text) {
      return {
        nodeType: 3,
        textContent: String(text),
        data: String(text),
        nodeValue: String(text),
        parentNode: null
      };
    },
    createComment: function (text) { return { nodeType: 8, textContent: String(text), data: String(text) }; },
    createDocumentFragment: function () {
      return {
        nodeType: 11,
        children: [],
        __fragment: true,
        appendChild: function (child) { this.children.push(child); return child; }
      };
    },
    getElementById: function (id) { return elements[String(id)] || null; },
    querySelector: query,
    querySelectorAll: function () { return []; },
    getElementsByTagName: function () { return []; },
    getElementsByClassName: function () { return []; },
    getElementsByName: function () { return []; },
    addEventListener: function (type, fn) { addListener(type, fn); },
    removeEventListener: function () {},
    dispatchEvent: function () { return true; },
    write: function () {
      for (var i = 0; i < arguments.length; i++) addWrite(arguments[i]);
    },
    writeln: function () {
      for (var i = 0; i < arguments.length; i++) addWrite(arguments[i]);
      addWrite("\n");
    },
    open: function () {},
    close: function () {},
    execCommand: function () { return false; },
    hasFocus: function () { return true; },
    getSelection: function () { return null; },
    elementFromPoint: function () { return null; }
  };

  var pageTitle = String(cfg.title || "");
  Object.defineProperty(document, "title", {
    get: function () { return pageTitle; },
    set: function (value) {
      pageTitle = String(value);
      state.title = pageTitle;
    },
    configurable: false
  });

  var location = cfg.location || {};
  location.assign = function () {};
  location.replace = function () {};
  location.reload = function () {};

  var navigator = {
    userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Nest/0.1",
    appName: "Netscape",
    appVersion: "5.0 (Windows)",
    platform: "Win32",
    product: "Nest",
    language: "en-US",
    languages: ["en-US", "en"],
    onLine: true,
    cookieEnabled: false,
    hardwareConcurrency: 4,
    maxTouchPoints: 0
  };

  function observer() {
    this.observe = function () {};
    this.disconnect = function () {};
    this.takeRecords = function () { return []; };
  }

  globalThis.window = globalThis;
  globalThis.self = globalThis;
  globalThis.top = globalThis;
  globalThis.parent = globalThis;
  globalThis.frames = globalThis;
  globalThis.document = document;
  globalThis.location = location;
  globalThis.navigator = navigator;
  globalThis.screen = {
    width: cfg.width,
    height: cfg.height,
    availWidth: cfg.width,
    availHeight: cfg.height,
    colorDepth: 24,
    pixelDepth: 24
  };
  globalThis.history = {
    length: 1,
    state: null,
    pushState: function () {},
    replaceState: function () {},
    back: function () {},
    forward: function () {},
    go: function () {}
  };
  globalThis.console = {
    log: function () { pushLog(arguments); },
    info: function () { pushLog(arguments); },
    warn: function () { pushLog(arguments); },
    error: function () { pushLog(arguments); },
    debug: function () { pushLog(arguments); },
    trace: function () { pushLog(arguments); },
    dir: function () { pushLog(arguments); },
    table: function () { pushLog(arguments); },
    assert: function () {},
    time: function () {},
    timeEnd: function () {},
    group: function () {},
    groupEnd: function () {}
  };
  globalThis.innerWidth = cfg.width;
  globalThis.innerHeight = cfg.height;
  globalThis.outerWidth = cfg.width;
  globalThis.outerHeight = cfg.height;
  globalThis.devicePixelRatio = 1;
  globalThis.scrollX = 0;
  globalThis.scrollY = 0;
  globalThis.pageXOffset = 0;
  globalThis.pageYOffset = 0;
  globalThis.setTimeout = function (fn, delay) {
    return addTimer(fn, delay, false, Array.prototype.slice.call(arguments, 2));
  };
  globalThis.setInterval = function (fn, delay) {
    return addTimer(fn, delay, true, Array.prototype.slice.call(arguments, 2));
  };
  globalThis.clearTimeout = clearTimer;
  globalThis.clearInterval = clearTimer;
  globalThis.requestAnimationFrame = function (fn) {
    if (typeof fn === "function") state.rafs.push({ fn: fn, args: [16] });
    return ++timerId;
  };
  globalThis.cancelAnimationFrame = function () {};
  globalThis.queueMicrotask = function (fn) {
    if (typeof fn === "function") state.micros.push({ fn: fn, args: [] });
  };
  globalThis.addEventListener = addListener;
  globalThis.removeEventListener = function () {};
  globalThis.dispatchEvent = function () { return true; };
  globalThis.matchMedia = function (query) {
    return {
      matches: false,
      media: String(query),
      addListener: function () {},
      removeListener: function () {},
      addEventListener: function () {},
      removeEventListener: function () {}
    };
  };
  globalThis.getComputedStyle = function () {
    return {
      getPropertyValue: function () { return ""; },
      length: 0,
      item: function () { return ""; }
    };
  };
  globalThis.scrollTo = function () {};
  globalThis.scrollBy = function () {};
  globalThis.scroll = function () {};
  globalThis.alert = function (message) { pushLog([message]); };
  globalThis.confirm = function () { return false; };
  globalThis.prompt = function () { return null; };
  globalThis.open = function () { return null; };
  globalThis.close = function () {};
  globalThis.focus = function () {};
  globalThis.blur = function () {};
  globalThis.atob = atob;
  globalThis.btoa = btoa;
  globalThis.localStorage = makeStorage();
  globalThis.sessionStorage = makeStorage();
  globalThis.crypto = {
    getRandomValues: function (array) {
      for (var i = 0; i < array.length; i++) array[i] = Math.floor(Math.random() * 256);
      return array;
    },
    randomUUID: function () {
      function part(length) {
        var out = "";
        for (var i = 0; i < length; i++) out += "0123456789abcdef".charAt(Math.floor(Math.random() * 16));
        return out;
      }
      return part(8) + "-" + part(4) + "-4" + part(3) + "-8" + part(3) + "-" + part(12);
    }
  };
  globalThis.performance = {
    now: function () { return Date.now(); },
    timeOrigin: Date.now()
  };
  globalThis.MutationObserver = observer;
  globalThis.IntersectionObserver = observer;
  globalThis.ResizeObserver = observer;
  globalThis.Image = function () { return new Element("img"); };
  globalThis.Audio = function () {
    return {
      play: function () {},
      pause: function () {},
      addEventListener: function () {},
      removeEventListener: function () {}
    };
  };
  globalThis.HTMLElement = Element;
  globalThis.Element = Element;
  globalThis.CSS = { supports: function () { return false; } };
  globalThis.process = { env: { NODE_ENV: "production" } };
  globalThis.Event = function (type) {
    this.type = String(type);
    this.bubbles = false;
    this.defaultPrevented = false;
    this.preventDefault = function () { this.defaultPrevented = true; };
    this.stopPropagation = function () {};
  };
  globalThis.CustomEvent = globalThis.Event;

  state.start = function () {
    fire("DOMContentLoaded");
    drain(2);
    fire("load");
    drain(4);
  };
  state.drain = drain;
  state.finalize = function () {
    if (body._dirty) body._sync();
    for (var id in elements) {
      if (elements[id]._dirty) elements[id]._sync();
    }
  };

  Object.defineProperty(globalThis, "__nest", {
    value: state,
    writable: false,
    configurable: false,
    enumerable: false
  });
})(__NEST_CONFIG__);"##;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::html;

    fn page(source: &str) -> html::Document {
        html::parse(source)
    }

    #[test]
    fn runs_inline_javascript() {
        let mut document = page(
            r#"<html><head><title>Before</title></head><body>
            <h1 id="headline">Old</h1>
            <script>
              document.title = "After";
              document.getElementById("headline").textContent = "New";
              document.write("<p id='written'>From write</p>");
              console.log("hello", 2);
            </script>
            </body></html>"#,
        );

        let report = run(&mut document, "http://example.test/", (800, 600));

        assert_eq!(report.ran, 1, "{:?}", report.errors);
        assert_eq!(report.failed, 0, "{:?}", report.errors);
        assert_eq!(document.title, "After");
        assert!(report.logs.iter().any(|line| line == "hello 2"));
        assert!(report.errors.is_empty(), "{:?}", report.errors);

        let body = document.body().unwrap();
        let text = format!("{body:?}");
        assert!(text.contains("New"));
        assert!(text.contains("From write"));
    }

    #[test]
    fn a_script_error_does_not_stop_the_next_script() {
        let mut document = page(
            r#"<body><script>throw new Error("boom")</script>
            <script>document.title = "Still here"</script></body>"#,
        );

        let report = run(&mut document, "http://example.test/", (800, 600));

        assert_eq!(report.failed, 1, "{:?}", report.errors);
        assert_eq!(report.ran, 1);
        assert!(report.errors[0].contains("boom"), "{:?}", report.errors);
        assert_eq!(document.title, "Still here");
    }

    #[test]
    fn load_events_and_timers_run() {
        let mut document = page(
            r#"<body><script>
              document.addEventListener("DOMContentLoaded", function () {
                document.title = "Ready";
              });
              setTimeout(function () { console.log("timer"); }, 0);
            </script></body>"#,
        );

        let report = run(&mut document, "http://example.test/", (800, 600));

        assert_eq!(document.title, "Ready");
        assert!(report.logs.iter().any(|line| line == "timer"));
    }

    #[test]
    fn script_can_read_existing_text_and_add_elements() {
        let mut document = page(
            r#"<body><p id="x">Hello</p><script>
            document.getElementById("x").textContent += " world";
            var span = document.createElement("span");
            span.textContent = " Added";
            document.body.appendChild(span);
            </script></body>"#,
        );

        let report = run(&mut document, "http://example.test/", (800, 600));

        assert_eq!(report.failed, 0, "{:?}", report.errors);
        let body = format!("{:?}", document.body().unwrap());
        assert!(body.contains("Hello world"), "{body}");
        assert!(body.contains("Added"), "{body}");
    }

    #[test]
    fn body_inner_html_replaces_the_body() {
        let mut document = page(
            r#"<body><p>Old</p><script>document.body.innerHTML = "<p>New body</p>";</script></body>"#,
        );

        let report = run(&mut document, "http://example.test/", (800, 600));

        assert_eq!(report.failed, 0, "{:?}", report.errors);
        let body = format!("{:?}", document.body().unwrap());
        assert!(body.contains("New body"), "{body}");
        assert!(!body.contains("Old"), "{body}");
    }

    #[test]
    fn body_inner_html_can_be_read_and_extended() {
        let mut document = page(
            r#"<body><p>Start</p><script>document.body.innerHTML += "<p>More</p>";</script></body>"#,
        );

        let report = run(&mut document, "http://example.test/", (800, 600));

        assert_eq!(report.failed, 0, "{:?}", report.errors);
        let body = format!("{:?}", document.body().unwrap());
        assert!(body.contains("Start"), "{body}");
        assert!(body.contains("More"), "{body}");
    }

    #[test]
    fn stops_an_endless_loop_and_continues() {
        let mut document = page(
            r#"<body><script>while (true) {}</script>
            <script>document.title = "After the loop"</script></body>"#,
        );

        let report = run(&mut document, "http://example.test/", (800, 600));

        assert!(report.failed >= 1, "{:?}", report.errors);
        assert_eq!(document.title, "After the loop");
    }
}
