// Block and inline layout with simple word wrapping.

use std::path::Path;

use crate::css::{self, Align, Color, Display, Style};
use crate::html::{Document, Node};

pub struct Fonts {
    regular: fontdue::Font,
    bold: fontdue::Font,
}

impl Fonts {
    pub fn load() -> Result<Self, String> {
        let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_owned());
        let root = Path::new(&dir).join("Fonts");

        let regular = first_font(&root, &["segoeui.ttf", "arial.ttf", "tahoma.ttf"])
            .ok_or_else(|| format!("no usable font found in {}", root.display()))?;
        let bold = first_font(&root, &["segoeuib.ttf", "arialbd.ttf"])
            .unwrap_or_else(|| first_font(&root, &["segoeui.ttf", "arial.ttf"]).unwrap());

        Ok(Self { regular, bold })
    }

    pub fn font(&self, bold: bool) -> &fontdue::Font {
        if bold { &self.bold } else { &self.regular }
    }

    pub fn measure(&self, text: &str, size: f32, bold: bool) -> f32 {
        let font = self.font(bold);
        let mut width = 0.0;
        for ch in text.chars() {
            width += font.metrics(ch, size).advance_width;
        }
        width
    }

    pub fn ascent(&self, size: f32, bold: bool) -> f32 {
        self.font(bold)
            .horizontal_line_metrics(size)
            .map(|metrics| metrics.ascent)
            .unwrap_or(size * 0.8)
    }
}

fn first_font(root: &Path, names: &[&str]) -> Option<fontdue::Font> {
    for name in names {
        let Ok(bytes) = std::fs::read(root.join(name)) else {
            continue;
        };
        if let Ok(font) = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()) {
            return Some(font);
        }
    }
    None
}

#[derive(Debug, Clone)]
pub enum Prim {
    Rect {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        color: Color,
    },
    Text {
        x: i32,
        baseline: i32,
        size: f32,
        bold: bool,
        underline: bool,
        color: Color,
        text: String,
    },
}

pub struct Layout {
    pub height: i32,
    pub prims: Vec<Prim>,
    pub background: Color,
}

struct Segment {
    text: String,
    style: Style,
}

struct Word {
    text: String,
    style: Style,
    space_before: bool,
}

pub fn layout(document: &Document, fonts: &Fonts, width: i32) -> Layout {
    let mut context = Context {
        fonts,
        rules: &document.rules,
        prims: Vec::new(),
        y: 0,
    };

    let base = css::base_style();
    let body = document.body().unwrap_or(&document.root);
    let body_style = context.style_for(body, &base);
    let html_style = document.html().map(|node| context.style_for(node, &base));
    let background = body_style
        .background
        .or_else(|| html_style.as_ref().and_then(|style| style.background))
        .unwrap_or(css::WHITE);
    context.block(body, &body_style, 0, width);

    Layout {
        height: context.y,
        prims: context.prims,
        background,
    }
}

struct Context<'a> {
    fonts: &'a Fonts,
    rules: &'a [css::Rule],
    prims: Vec<Prim>,
    y: i32,
}

impl Context<'_> {
    fn style_for(&self, node: &Node, parent: &Style) -> Style {
        let mut style = parent.clone();
        style.background = None;
        style.margin_top = 0;
        style.margin_bottom = 0;
        style.margin_left = 0;
        style.margin_right = 0;
        style.padding_top = 0;
        style.padding_bottom = 0;
        style.padding_left = 0;
        style.padding_right = 0;
        style.display = if css::is_inline_tag(&node.tag) {
            Display::Inline
        } else {
            Display::Block
        };

        css::apply_tag_defaults(&mut style, &node.tag);

        for rule in self.rules {
            if css::selector_matches(&rule.selector, node) {
                css::apply(&mut style, &rule.decls);
            }
        }
        if let Some(inline) = node.attr("style") {
            css::apply(&mut style, &css::parse_decls(inline));
        }

        style
    }

    fn block(&mut self, node: &Node, style: &Style, x: i32, width: i32) {
        if style.display == Display::None {
            return;
        }

        let mut outer_width = (width - style.margin_left - style.margin_right).max(1);
        if let Some(max_width) = style.max_width {
            outer_width = outer_width.min(max_width.max(1));
        }
        let outer_x = if style.margin_auto {
            x + ((width - outer_width).max(0) / 2)
        } else {
            x + style.margin_left
        };
        self.y += style.margin_top;

        let top = self.y;
        let inner_x = outer_x + style.padding_left;
        let inner_width = (outer_width - style.padding_left - style.padding_right).max(1);
        let background_at = style.background.map(|_| self.prims.len());

        if node.tag == "hr" {
            self.y += 1;
            self.prims.push(Prim::Rect {
                x: inner_x,
                y: self.y,
                w: inner_width,
                h: 1,
                color: Color::rgb(200, 200, 200),
            });
        } else if node.tag == "li" {
            let baseline = self.y + self.fonts.ascent(style.font_size, false).round() as i32;
            self.prims.push(Prim::Text {
                x: inner_x,
                baseline,
                size: style.font_size,
                bold: false,
                underline: false,
                color: style.color,
                text: "•".to_owned(),
            });
            self.flow(node, style, inner_x + 16, (inner_width - 16).max(1));
        } else {
            self.flow(node, style, inner_x, inner_width);
        }

        self.y += style.padding_bottom;
        let bottom = self.y;
        self.y += style.margin_bottom;

        if let (Some(color), Some(at)) = (style.background, background_at) {
            let height = (bottom - top).max(0);
            if height > 0 {
                self.prims.insert(
                    at,
                    Prim::Rect {
                        x: outer_x,
                        y: top,
                        w: outer_width,
                        h: height,
                        color,
                    },
                );
            }
        }
    }

    fn flow(&mut self, node: &Node, parent: &Style, x: i32, width: i32) {
        let mut run: Vec<Segment> = Vec::new();

        for child in &node.children {
            match child.tag.as_str() {
                "head" | "title" | "meta" | "link" | "style" | "script" | "noscript" => continue,
                "#text" => {
                    run.push(Segment {
                        text: child.text.clone(),
                        style: parent.clone(),
                    });
                    continue;
                }
                "br" => {
                    self.flush(&mut run, x, width, parent.align);
                    continue;
                }
                _ => {}
            }

            let style = self.style_for(child, parent);
            if style.display == Display::None || child.tag == "noscript" {
                continue;
            }

            if style.display == Display::Block || !css::is_inline_tag(&child.tag) {
                self.flush(&mut run, x, width, parent.align);
                self.block(child, &style, x, width);
            } else {
                self.collect(child, &style, &mut run, x, width, parent.align);
            }
        }

        self.flush(&mut run, x, width, parent.align);
    }

    fn collect(
        &mut self,
        node: &Node,
        style: &Style,
        run: &mut Vec<Segment>,
        x: i32,
        width: i32,
        align: Align,
    ) {
        for child in &node.children {
            if child.tag == "#text" {
                run.push(Segment {
                    text: child.text.clone(),
                    style: style.clone(),
                });
            } else if child.tag == "br" {
                self.flush(run, x, width, align);
            } else if child.tag == "noscript" {
                continue;
            } else {
                let child_style = self.style_for(child, style);
                if child_style.display == Display::None {
                    continue;
                }
                if child_style.display == Display::Block {
                    self.flush(run, x, width, align);
                    self.block(child, &child_style, x, width);
                } else {
                    self.collect(child, &child_style, run, x, width, align);
                }
            }
        }
    }

    fn flush(&mut self, run: &mut Vec<Segment>, x: i32, width: i32, align: Align) {
        if run.is_empty() {
            return;
        }

        let segments = std::mem::take(run);
        let mut words: Vec<Word> = Vec::new();
        let mut pending_space = false;
        for segment in segments {
            let mut first_in_segment = true;
            for text in segment.text.split_whitespace() {
                let space_before = if words.is_empty() {
                    false
                } else {
                    pending_space || !first_in_segment
                };
                words.push(Word {
                    text: text.to_owned(),
                    style: segment.style.clone(),
                    space_before,
                });
                first_in_segment = false;
            }
            pending_space = segment
                .text
                .chars()
                .last()
                .is_some_and(char::is_whitespace);
        }
        if words.is_empty() {
            return;
        }

        let mut index = 0usize;
        while index < words.len() {
            let mut line: Vec<(usize, f32, f32)> = Vec::new();
            let mut line_width = 0.0f32;
            let mut max_size = 0.0f32;
            let mut line_bold = false;

            while index < words.len() {
                let word = &words[index];
                let word_width = self.fonts.measure(&word.text, word.style.font_size, word.style.bold);
                let space_width = if line.is_empty() || !word.space_before {
                    0.0
                } else {
                    self.fonts.measure(" ", word.style.font_size, word.style.bold)
                };

                if !line.is_empty() && line_width + space_width + word_width > width as f32 {
                    break;
                }

                line_width += space_width + word_width;
                max_size = max_size.max(word.style.font_size);
                line_bold |= word.style.bold;
                line.push((index, space_width, word_width));
                index += 1;
            }

            if line.is_empty() {
                break;
            }

            let line_height = (max_size * 1.4).max(16.0);
            let baseline = self.y + self.fonts.ascent(max_size, line_bold).round() as i32;
            let start = match align {
                Align::Left => x as f32,
                Align::Center => x as f32 + (width as f32 - line_width) / 2.0,
                Align::Right => x as f32 + width as f32 - line_width,
            };
            let mut pen = start;

            for (word_index, space_width, word_width) in line {
                pen += space_width;
                let word = &words[word_index];
                let word_x = pen.round() as i32;
                self.prims.push(Prim::Text {
                    x: word_x,
                    baseline,
                    size: word.style.font_size,
                    bold: word.style.bold,
                    underline: word.style.underline,
                    color: word.style.color,
                    text: word.text.clone(),
                });
                pen += word_width;
            }

            self.y += line_height.round() as i32;
        }
    }
}
