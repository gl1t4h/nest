//! Nest: a small web engine in Rust that runs JavaScript.
//!
//! Nest fetches a page, parses the HTML and a part of the CSS, runs its classic
//! scripts with QuickJS, lays out block and inline boxes, and paints text and
//! rectangles with a system font. It is not a browser: it has no full DOM,
//! images, `fetch`, WebSocket or WebRTC.

mod css;
mod html;
mod js;
mod layout;
mod paint;

pub use css::Color;

use std::time::Duration;

pub const BAR_HEIGHT: i32 = 30;
const MAX_BODY: usize = 3_000_000;

pub struct Engine {
    document: html::Document,
    fonts: layout::Fonts,
    layout: layout::Layout,
    viewport: (i32, i32),
    scroll: i32,
    pub url: String,
    pub title: String,
    pub status: String,
    pub note: Option<String>,
    pub scripts_run: usize,
    pub scripts_failed: usize,
    pub scripts_skipped: usize,
    pub script_ms: u128,
    pub script_log: Vec<String>,
    pub script_errors: Vec<String>,
}

impl Engine {
    pub fn load(url: &str) -> Result<Self, String> {
        let agent = http_agent(20);
        let (bytes, status) = fetch_bytes(&agent, url, MAX_BODY)?;
        let body = String::from_utf8_lossy(&bytes).into_owned();
        let size = ((bytes.len() as f64) / 1024.0).round() as usize;

        let mut document = html::parse(&body);
        let report = js::run(&mut document, url, (1100, 800));
        Self::build(document, url, format!("{status} · {size} KB"), report)
    }

    pub fn from_html(source: &str, url: &str) -> Result<Self, String> {
        let mut document = html::parse(source);
        let report = js::run(&mut document, url, (1100, 800));
        Self::build(document, url, "local".to_owned(), report)
    }

    pub fn error_page(url: &str, message: &str) -> Self {
        let html = format!(
            "<html><body><h1>Cannot load this page</h1><p>{}</p><p>{}</p></body></html>",
            escape(url),
            escape(message)
        );
        match Self::from_html(&html, url) {
            Ok(engine) => engine,
            Err(error) => panic!("cannot start the engine: {error}"),
        }
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let width = (width as i32).max(320);
        let height = (height as i32).max(200);
        if self.viewport == (width, height) {
            return;
        }
        self.viewport = (width, height);
        self.layout = layout::layout(&self.document, &self.fonts, width);
        self.clamp_scroll();
    }

    pub fn scroll_by(&mut self, delta: i32) {
        self.scroll += delta;
        self.clamp_scroll();
    }

    pub fn paint(&self, buffer: &mut [u32]) {
        let (width, height) = self.viewport;
        if width <= 0 || height <= 0 || buffer.len() < (width * height) as usize {
            return;
        }
        let buffer_width = width as usize;
        let buffer_height = height as usize;

        paint::fill(
            buffer,
            buffer_width,
            buffer_height,
            (0, 0, width, height),
            self.layout.background,
        );

        let offset = BAR_HEIGHT - self.scroll;
        for prim in &self.layout.prims {
            match prim {
                layout::Prim::Rect { x, y, w, h, color } => {
                    paint::fill(buffer, buffer_width, buffer_height, (*x, y + offset, *w, *h), *color);
                }
                layout::Prim::Text {
                    x,
                    baseline,
                    size,
                    bold,
                    underline,
                    color,
                    text,
                } => {
                    let line = baseline + offset;
                    if line < BAR_HEIGHT || line - *size as i32 > height {
                        continue;
                    }
                    paint::text(
                        buffer,
                        buffer_width,
                        buffer_height,
                        *x,
                        line,
                        text,
                        *size,
                        *bold,
                        *color,
                        *underline,
                        &self.fonts,
                    );
                }
            }
        }

        // The status bar covers the top of the page.
        paint::fill(buffer, buffer_width, buffer_height, (0, 0, width, BAR_HEIGHT), css::BAR);
        paint::fill(
            buffer,
            buffer_width,
            buffer_height,
            (0, BAR_HEIGHT - 1, width, 1),
            Color::rgb(62, 65, 70),
        );

        let title = fit(&self.title, 13.0, &self.fonts, width - 340);
        paint::text(
            buffer,
            buffer_width,
            buffer_height,
            10,
            BAR_HEIGHT - 9,
            &title,
            13.0,
            false,
            css::WHITE,
            false,
            &self.fonts,
        );

        let status_text;
        let (right, color): (&str, css::Color) = match &self.note {
            Some(note) => (note, css::NOTE),
            None => {
                status_text = format!("{} · {}", self.url, self.status);
                (&status_text, css::WHITE)
            }
        };
        let right = fit(right, 12.0, &self.fonts, width - 380);
        let right_width = self.fonts.measure(&right, 12.0, false).round() as i32;
        paint::text(
            buffer,
            buffer_width,
            buffer_height,
            (width - 10 - right_width).max(10),
            BAR_HEIGHT - 9,
            &right,
            12.0,
            false,
            color,
            false,
            &self.fonts,
        );
    }

    fn build(
        document: html::Document,
        url: &str,
        mut status: String,
        report: js::Report,
    ) -> Result<Self, String> {
        let fonts = layout::Fonts::load()?;
        let viewport = (1100, 800);
        let layout = layout::layout(&document, &fonts, viewport.0);

        let mut title = if document.title.trim().is_empty() {
            url.to_owned()
        } else {
            document.title.trim().to_owned()
        };
        if title.chars().count() > 300 {
            title = title.chars().take(300).collect();
        }

        let total_scripts = report.ran + report.failed + report.skipped;
        if total_scripts > 0 {
            if report.ran == total_scripts {
                status.push_str(&format!(" · JS {}", report.ran));
            } else {
                status.push_str(&format!(" · JS {}/{}", report.ran, total_scripts));
            }
        }

        let note = report.errors.first().map(|error| {
            let line = error.replace(['\n', '\r'], " ");
            let mut text: String = line.chars().take(180).collect();
            if line.chars().count() > 180 {
                text.push('…');
            }
            format!("JavaScript: {text}")
        });

        Ok(Self {
            document,
            fonts,
            layout,
            viewport,
            scroll: 0,
            url: url.to_owned(),
            title,
            status,
            note,
            scripts_run: report.ran,
            scripts_failed: report.failed,
            scripts_skipped: report.skipped,
            script_ms: report.elapsed_ms,
            script_log: report.logs,
            script_errors: report.errors,
        })
    }

    fn clamp_scroll(&mut self) {
        let visible = (self.viewport.1 - BAR_HEIGHT).max(1);
        let maximum = (self.layout.height - visible).max(0);
        self.scroll = self.scroll.clamp(0, maximum);
    }
}

/// An HTTP agent with a fixed timeout and a browser-like user agent.
pub(crate) fn http_agent(timeout_secs: u64) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) Nest/0.1")
        .build();
    config.into()
}

/// Read at most `limit` bytes. A body that is cut in the middle of a character
/// is decoded with replacement, never a panic.
pub(crate) fn fetch_bytes(
    agent: &ureq::Agent,
    url: &str,
    limit: usize,
) -> Result<(Vec<u8>, u16), String> {
    let mut response = agent.get(url).call().map_err(|error| format!("{error}"))?;
    let status = response.status().as_u16();

    use std::io::Read;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .with_config()
        .reader()
        .take(limit as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("{error}"))?;

    Ok((bytes, status))
}

fn fit(text: &str, size: f32, fonts: &layout::Fonts, max_width: i32) -> String {
    if fonts.measure(text, size, false) <= max_width as f32 {
        return text.to_owned();
    }

    let mut out = String::new();
    for ch in text.chars() {
        out.push(ch);
        if fonts.measure(&out, size, false) > max_width as f32 {
            out.pop();
            break;
        }
    }
    out.push('…');
    out
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
