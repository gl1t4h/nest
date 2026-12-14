// A small HTML parser. It builds a tree of tags and text, collects style
// blocks and script blocks, and can change the tree after a script runs.

use crate::css;

#[derive(Debug, Clone)]
pub struct Node {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
    pub text: String,
}

impl Node {
    pub fn element(tag: &str) -> Self {
        Self {
            tag: tag.to_owned(),
            attrs: Vec::new(),
            children: Vec::new(),
            text: String::new(),
        }
    }

    pub fn text(text: &str) -> Self {
        let mut node = Self::element("#text");
        node.text = text.to_owned();
        node
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// Text without script, style, head or noscript content.
    pub fn text_content(&self) -> String {
        if self.tag == "#text" {
            return self.text.clone();
        }
        if matches!(
            self.tag.as_str(),
            "script" | "style" | "head" | "title" | "noscript"
        ) {
            return String::new();
        }

        let mut out = String::new();
        for child in &self.children {
            out.push_str(&child.text_content());
        }
        out
    }

    /// The child HTML of this node, for a script that reads `innerHTML`.
    pub fn inner_html(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            out.push_str(&child.to_html());
        }
        out
    }

    /// This node and its children as HTML. Script and style content is not
    /// included.
    pub fn to_html(&self) -> String {
        if self.tag == "#text" {
            return escape_text(&self.text);
        }
        if matches!(self.tag.as_str(), "script" | "style") {
            return String::new();
        }

        let mut out = String::new();
        out.push('<');
        out.push_str(&self.tag);
        for (key, value) in &self.attrs {
            out.push(' ');
            out.push_str(key);
            out.push_str("=\"");
            out.push_str(&escape_attr(value));
            out.push('"');
        }
        out.push('>');
        for child in &self.children {
            out.push_str(&child.to_html());
        }
        out.push_str("</");
        out.push_str(&self.tag);
        out.push('>');
        out
    }
}

/// One classic script in document order. External scripts have a source and no
/// code yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub src: Option<String>,
    pub code: String,
    pub module: bool,
}

#[derive(Debug)]
pub struct Document {
    pub root: Node,
    pub title: String,
    pub rules: Vec<css::Rule>,
    pub scripts: Vec<Script>,
}

impl Document {
    pub fn body(&self) -> Option<&Node> {
        Self::find(&self.root, "body")
    }

    pub fn html(&self) -> Option<&Node> {
        Self::find(&self.root, "html")
    }

    fn find<'a>(node: &'a Node, tag: &str) -> Option<&'a Node> {
        if node.tag == tag {
            return Some(node);
        }
        for child in &node.children {
            if let Some(found) = Self::find(child, tag) {
                return Some(found);
            }
        }
        None
    }

    pub fn body_mut(&mut self) -> Option<&mut Node> {
        Self::find_mut(&mut self.root, "body")
    }

    fn find_mut<'a>(node: &'a mut Node, tag: &str) -> Option<&'a mut Node> {
        if node.tag == tag {
            return Some(node);
        }
        for child in &mut node.children {
            if let Some(found) = Self::find_mut(child, tag) {
                return Some(found);
            }
        }
        None
    }

    fn find_id_mut<'a>(node: &'a mut Node, id: &str) -> Option<&'a mut Node> {
        if node.attr("id") == Some(id) {
            return Some(node);
        }
        for child in &mut node.children {
            if let Some(found) = Self::find_id_mut(child, id) {
                return Some(found);
            }
        }
        None
    }

    /// The elements that a script can find with `getElementById`, with their
    /// starting text and HTML. The cap keeps a huge page from making the
    /// script setup string too big.
    pub fn id_contents(&self) -> Vec<(String, String, String, String)> {
        fn walk(node: &Node, out: &mut Vec<(String, String, String, String)>) {
            if out.len() >= 500 {
                return;
            }
            if let Some(id) = node.attr("id") {
                let id = id.trim();
                if !id.is_empty() && !out.iter().any(|(seen, _, _, _)| seen == id) {
                    out.push((
                        id.to_owned(),
                        node.tag.clone(),
                        node.text_content(),
                        node.inner_html(),
                    ));
                }
            }
            for child in &node.children {
                walk(child, out);
            }
        }

        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }

    /// Replace the body with a fragment, as `document.body.innerHTML` does.
    pub fn set_body_html(&mut self, html: &str) {
        let fragment = parse(html);
        if let Some(body) = self.body_mut() {
            body.children = fragment.root.children;
        }
    }

    /// Replace the body with one text node.
    pub fn set_body_text(&mut self, text: &str) {
        if let Some(body) = self.body_mut() {
            body.children = vec![Node::text(text)];
        }
    }

    /// Add a fragment to the end of the body, as `document.write` does after
    /// the page has loaded.
    pub fn append_html(&mut self, html: &str) {
        let fragment = parse(html);
        if let Some(body) = self.body_mut() {
            body.children.extend(fragment.root.children);
        }
    }

    /// Set the text of the first element with this id. False when no element
    /// has the id.
    pub fn set_node_text(&mut self, id: &str, text: &str) -> bool {
        let Some(node) = Self::find_id_mut(&mut self.root, id) else {
            return false;
        };
        node.children = vec![Node::text(text)];
        true
    }

    /// Set the children of the first element with this id.
    pub fn set_node_html(&mut self, id: &str, html: &str) -> bool {
        let fragment = parse(html);
        let Some(node) = Self::find_id_mut(&mut self.root, id) else {
            return false;
        };
        node.children = fragment.root.children;
        true
    }
}

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
    "source", "track", "wbr",
];

pub fn parse(source: &str) -> Document {
    let mut root = Node::element("#document");
    let mut stack: Vec<Node> = Vec::new();
    let mut title = String::new();
    let mut rules = Vec::new();
    let mut scripts = Vec::new();
    let bytes = source.as_bytes();
    let mut index = 0usize;

    while index < bytes.len() {
        if bytes[index] == b'<' {
            if source[index..].starts_with("<!--") {
                index = find(source, index + 4, "-->").map_or(bytes.len(), |at| at + 3);
                continue;
            }
            if matches!(bytes.get(index + 1), Some(b'!') | Some(b'?')) {
                index = find_byte(bytes, index, b'>').map_or(bytes.len(), |at| at + 1);
                continue;
            }
            if bytes.get(index + 1) == Some(&b'/') {
                // Closing tag.
                let end = find_byte(bytes, index, b'>').unwrap_or(bytes.len());
                let name = source[index + 2..end]
                    .trim()
                    .trim_end_matches('/')
                    .to_ascii_lowercase();
                if !name.is_empty() {
                    close(&mut root, &mut stack, &name);
                }
                index = (end + 1).min(bytes.len());
                continue;
            }

            // Opening tag.
            let end = find_byte(bytes, index, b'>').unwrap_or(bytes.len());
            let inner = &source[index + 1..end];
            let self_closing = inner.trim_end().ends_with('/');
            let inner = inner.trim_end().trim_end_matches('/');
            let (name, attrs) = parse_tag(inner);
            index = (end + 1).min(bytes.len());
            if name.is_empty() {
                continue;
            }

            if name == "script" {
                let kind = attrs
                    .iter()
                    .find(|(key, _)| key == "type")
                    .map(|(_, value)| value.as_str())
                    .unwrap_or("");
                let no_module = attrs.iter().any(|(key, _)| key == "nomodule");
                let src = attrs
                    .iter()
                    .find(|(key, _)| key == "src")
                    .map(|(_, value)| value.trim().to_owned())
                    .filter(|value| !value.is_empty());
                let close = find_case(source, index, "</script").unwrap_or(source.len());
                let code = if src.is_some() {
                    String::new()
                } else {
                    source[index..close].to_owned()
                };

                if !no_module && javascript_type(kind) && (src.is_some() || !code.trim().is_empty()) {
                    scripts.push(Script {
                        src,
                        code,
                        module: kind
                            .split(';')
                            .next()
                            .is_some_and(|value| value.trim().eq_ignore_ascii_case("module")),
                    });
                }

                index = skip_to_close_tag(source, index, "script");
                continue;
            }
            if name == "style" {
                let close = find_case(source, index, "</style").unwrap_or(source.len());
                rules.extend(css::parse_rules(&source[index..close]));
                index = skip_to_close_tag(source, index, "style");
                continue;
            }

            let mut node = Node::element(&name);
            node.attrs = attrs;
            if VOID.contains(&name.as_str()) || self_closing {
                push(&mut root, &mut stack, node);
            } else {
                stack.push(node);
            }
            continue;
        }

        // Text.
        let start = index;
        while index < bytes.len() && bytes[index] != b'<' {
            index += 1;
        }
        let raw = &source[start..index];
        if !raw.trim().is_empty() {
            let text = decode(raw);
            if stack.last().is_some_and(|node| node.tag == "title") {
                title.push_str(text.trim());
                title.push(' ');
            } else {
                push(&mut root, &mut stack, Node::text(&text));
            }
        }
    }

    while let Some(node) = stack.pop() {
        push(&mut root, &mut stack, node);
    }

    Document {
        root,
        title: title.trim().to_owned(),
        rules,
        scripts,
    }
}

fn javascript_type(kind: &str) -> bool {
    let kind = kind
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    kind.is_empty()
        || matches!(
            kind.as_str(),
            "text/javascript"
                | "application/javascript"
                | "text/ecmascript"
                | "application/ecmascript"
                | "module"
        )
}

fn push(root: &mut Node, stack: &mut Vec<Node>, node: Node) {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    } else {
        root.children.push(node);
    }
}

fn close(root: &mut Node, stack: &mut Vec<Node>, name: &str) {
    if let Some(position) = stack.iter().rposition(|node| node.tag == name) {
        while stack.len() > position {
            let node = stack.pop().unwrap();
            push(root, stack, node);
        }
    }
}

fn parse_tag(inner: &str) -> (String, Vec<(String, String)>) {
    let mut name = String::new();
    let mut chars = inner.chars().peekable();
    for ch in chars.by_ref() {
        if ch.is_whitespace() {
            break;
        }
        name.push(ch.to_ascii_lowercase());
    }

    let mut attrs = Vec::new();
    let rest: String = chars.collect();
    let mut index = 0usize;
    let bytes = rest.as_bytes();

    while index < bytes.len() {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && bytes[index] != b'='
        {
            index += 1;
        }
        let key = rest[start..index].to_ascii_lowercase();
        if key.is_empty() {
            index += 1;
            continue;
        }
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let mut value = String::new();
        if index < bytes.len() && bytes[index] == b'=' {
            index += 1;
            while index < bytes.len() && bytes[index].is_ascii_whitespace() {
                index += 1;
            }
            if index < bytes.len() && (bytes[index] == b'"' || bytes[index] == b'\'') {
                let quote = bytes[index];
                index += 1;
                let value_start = index;
                while index < bytes.len() && bytes[index] != quote {
                    index += 1;
                }
                value = rest[value_start..index].to_owned();
                index += 1;
            } else {
                let value_start = index;
                while index < bytes.len() && !bytes[index].is_ascii_whitespace() {
                    index += 1;
                }
                value = rest[value_start..index].to_owned();
            }
        }
        attrs.push((key, decode(&value)));
    }

    (name, attrs)
}

fn find_byte(bytes: &[u8], from: usize, byte: u8) -> Option<usize> {
    bytes[from..]
        .iter()
        .position(|candidate| *candidate == byte)
        .map(|offset| from + offset)
}

fn find(source: &str, from: usize, needle: &str) -> Option<usize> {
    source.get(from..)?.find(needle).map(|offset| from + offset)
}

fn find_case(source: &str, from: usize, needle: &str) -> Option<usize> {
    let bytes = source.as_bytes();
    let needle = needle.as_bytes();
    if needle.is_empty() || from >= bytes.len() {
        return None;
    }
    let last = bytes.len().saturating_sub(needle.len());
    (from..=last).find(|&start| bytes[start..start + needle.len()].eq_ignore_ascii_case(needle))
}

fn skip_to_close_tag(source: &str, from: usize, tag: &str) -> usize {
    let needle = format!("</{tag}");
    match find_case(source, from, &needle) {
        Some(at) => find_byte(source.as_bytes(), at, b'>').map_or(source.len(), |end| end + 1),
        None => source.len(),
    }
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_attr(text: &str) -> String {
    escape_text(text).replace('"', "&quot;")
}

fn decode(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_inline_and_external_scripts() {
        let document = parse(
            r#"<html><head><script src="/app.js"></script>
            <script type="application/json">{"a":1}</script></head>
            <body><script>console.log("hi")</script></body></html>"#,
        );

        assert_eq!(document.scripts.len(), 2);
        assert_eq!(document.scripts[0].src.as_deref(), Some("/app.js"));
        assert!(document.scripts[1].code.contains("console.log"));
    }

    #[test]
    fn can_change_an_element_by_id() {
        let mut document = parse(r#"<body><p id="x">old</p></body>"#);
        assert!(document.set_node_text("x", "new"));
        let body = document.body().unwrap();
        let paragraph = &body.children[0];
        assert_eq!(paragraph.children[0].text, "new");
    }
}
