# Nest

Nest is the small Rust web engine from RustCord, extended to run JavaScript.
It lives in this repository as a standalone package in `nest/`. The rest of
this repository is a fork of `rust-lang/rust`; Nest is not part of the Rust
compiler workspace.

Nest is not a browser. It runs classic `<script>` blocks with
[QuickJS](https://github.com/quickjs-ng/quickjs), a small JavaScript engine.
It gives scripts a small part of the browser API. It does not have a full DOM,
`fetch`, WebSocket, WebRTC, images or a CSS object model. Discord's web app
needs all of those, so `discord.com/app` still does not work in Nest.

## What it does

- Fetches one page over HTTPS: 20 s timeout, 3 MB body limit, no cookies.
- Parses HTML and part of CSS: tag, class and id selectors; colors; font size
  and weight; underline; margin, padding, max width and centering; left, center
  and right text; block and inline flow; word wrap; headings; lists and `hr`.
- Reads CSS only from `<style>` blocks and `style=` attributes. Linked
  stylesheets are not loaded.
- Runs classic scripts in document order, inline and external. External scripts
  need a full page URL and are limited to 6 scripts, 1.5 MB each, 4 MB in total
  and 12 s of loading. One script is stopped after 2 s. The QuickJS heap is
  capped at 32 MB. Module scripts are skipped.
- Gives scripts `document.title`, `document.write`, `document.body.innerHTML`
  and `textContent`, `getElementById` (for ids on the page), `console`, timers,
  `requestAnimationFrame`, `DOMContentLoaded` and `load` events, and in-memory
  local storage.
- Hides `<noscript>` content, as a browser with JavaScript does.
- Draws text with the system font in a small frame buffer window.
- Scrolls with the mouse wheel. F5 reloads. The status bar shows the page title,
  URL, HTTP status, size and script count.

## What it does not do

- No full DOM: `querySelector` finds ids only. Elements found by id have their
  starting text and HTML, but `document.body.children` is empty and there is no
  live parent/child tree. `createElement`/`appendChild` work for new nodes.
  Events other than `DOMContentLoaded`/`load` do not fire.
- No `fetch`, `XMLHttpRequest`, `WebSocket`, `RTCPeerConnection`, `indexedDB`,
  `localStorage` persistence, cookies or sessions.
- No images, video, sound or voice. Images are skipped.
- No clicking, typing or forms.
- No flexbox, grid, float, borders or media queries.
- A script loop is stopped after 2 s. The QuickJS heap is capped at 32 MB.
- Resizing does not re-run scripts, so `window.innerWidth` keeps the value from
  load time.

## Test results

Release build, 14 December 2026:

- A local page with one inline script and one external script changed its title
  and body text, logged to the console, and ran 2 scripts with 0 errors.
- `example.com` loaded and painted. Its `/s.js` script started, then stopped at
  `document.body.children[0].insertAdjacentHTML`, because Nest does not model
  existing child elements.
- `discord.com/app` loaded and painted a blank page with a note. Discord has 386
  script tags. Nest ran the first 6 and skipped 380 over its limits. The APIs
  Discord needs are not in Nest, so the app cannot start.

Memory after the page painted, one process, working set / private:

| Page | Working set | Private memory |
| --- | --- | --- |
| Local page with 2 scripts | 57.6 MB | 45.2 MB |
| `https://example.com` | 60.4 MB | 45.8 MB |
| `https://discord.com/app` | 61.4 MB | 46.8 MB |

The runtime is dropped after the page loads, so the memory does not stay
reserved between pages.

## Build and run

```sh
cd nest
cargo test
cargo run --release --example sample
cargo run --release --example render -- https://example.com target/example.png
```

`sample` renders a local page that changes its title and heading with
JavaScript. `render` saves a PNG of any URL and prints the script report.

Requirements: Rust 1.87 or newer and a C compiler for QuickJS. On Windows, the
MinGW GCC that the GNU Rust toolchain uses is enough.

## Design

| File | Contents |
| --- | --- |
| `src/lib.rs` | engine, fetch, layout, paint, status bar |
| `src/html.rs` | HTML parser, script collection, DOM changes |
| `src/js.rs` | QuickJS runtime, browser API, limits |
| `src/css.rs` | CSS subset |
| `src/layout.rs` | block and inline layout |
| `src/paint.rs` | rectangles and text in a pixel buffer |

The JavaScript runtime is created only when a page has scripts. The limits keep
a broken or hostile page from using all memory or CPU.
