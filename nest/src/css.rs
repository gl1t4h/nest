// A small part of CSS: colors, simple selectors and a few properties.

use crate::html::Node;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

pub const BLACK: Color = Color::rgb(0, 0, 0);
pub const WHITE: Color = Color::rgb(255, 255, 255);
pub const TEXT: Color = Color::rgb(32, 33, 36);
pub const LINK: Color = Color::rgb(6, 69, 173);
pub const BAR: Color = Color::rgb(32, 34, 37);
pub const NOTE: Color = Color::rgb(240, 177, 50);

#[derive(Clone, Debug)]
pub enum Selector {
    Any,
    Tag(String),
    Class(String),
    Id(String),
    TagClass(String, String),
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub selector: Selector,
    pub decls: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Block,
    Inline,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
pub struct Style {
    pub color: Color,
    pub background: Option<Color>,
    pub font_size: f32,
    pub bold: bool,
    pub underline: bool,
    pub display: Display,
    pub margin_top: i32,
    pub margin_bottom: i32,
    pub margin_left: i32,
    pub margin_right: i32,
    pub padding_top: i32,
    pub padding_bottom: i32,
    pub padding_left: i32,
    pub padding_right: i32,
    pub max_width: Option<i32>,
    pub margin_auto: bool,
    pub align: Align,
}

pub fn base_style() -> Style {
    Style {
        color: TEXT,
        background: None,
        font_size: 16.0,
        bold: false,
        underline: false,
        display: Display::Block,
        margin_top: 0,
        margin_bottom: 0,
        margin_left: 0,
        margin_right: 0,
        padding_top: 0,
        padding_bottom: 0,
        padding_left: 0,
        padding_right: 0,
        max_width: None,
        margin_auto: false,
        align: Align::Left,
    }
}

/// Parse all rules in a style block.
pub fn parse_rules(text: &str) -> Vec<Rule> {
    let text = strip_comments(text);
    let mut rules = Vec::new();
    let mut rest = text.as_str();

    while let Some(open) = rest.find('{') {
        let selector_text = rest[..open].trim().to_owned();
        let Some(close) = matching_brace(rest, open) else {
            break;
        };
        let body = &rest[open + 1..close];

        if !selector_text.starts_with('@') {
            let decls = parse_decls(body);
            for part in selector_text.split(',') {
                if let Some(selector) = parse_selector(part.trim()) {
                    rules.push(Rule {
                        selector,
                        decls: decls.clone(),
                    });
                }
            }
        }

        rest = &rest[close + 1..];
    }

    rules
}

/// Remove `/* ... */` comments so a comment cannot hide the next rule.
fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn matching_brace(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (offset, ch) in text[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + offset);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_selector(text: &str) -> Option<Selector> {
    // Ignore descendant selectors and pseudo classes.
    if text.is_empty()
        || text
            .chars()
            .any(|ch| matches!(ch, ' ' | '>' | ':' | '[' | '+' | '~'))
    {
        return None;
    }

    if text == "*" {
        return Some(Selector::Any);
    }
    if let Some(id) = text.strip_prefix('#') {
        return Some(Selector::Id(id.to_ascii_lowercase()));
    }
    if let Some(class) = text.strip_prefix('.') {
        return Some(Selector::Class(class.to_ascii_lowercase()));
    }
    if let Some((tag, class)) = text.split_once('.') {
        return Some(Selector::TagClass(
            tag.to_ascii_lowercase(),
            class.to_ascii_lowercase(),
        ));
    }
    Some(Selector::Tag(text.to_ascii_lowercase()))
}

pub fn parse_decls(text: &str) -> Vec<(String, String)> {
    let mut decls = Vec::new();
    for part in text.split(';') {
        let Some((name, value)) = part.split_once(':') else {
            continue;
        };
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim().to_owned();
        if !name.is_empty() && !value.is_empty() {
            decls.push((name, value));
        }
    }
    decls
}

pub fn selector_matches(selector: &Selector, node: &Node) -> bool {
    if node.tag == "#text" {
        return false;
    }
    let classes = node
        .attr("class")
        .unwrap_or("")
        .split_whitespace()
        .map(|class| class.to_ascii_lowercase())
        .collect::<Vec<_>>();
    let id = node.attr("id").unwrap_or("").to_ascii_lowercase();

    match selector {
        Selector::Any => true,
        Selector::Tag(tag) => node.tag == *tag,
        Selector::Class(class) => classes.contains(class),
        Selector::Id(wanted) => id == *wanted,
        Selector::TagClass(tag, class) => node.tag == *tag && classes.contains(class),
    }
}

pub fn apply(style: &mut Style, decls: &[(String, String)]) {
    for (name, value) in decls {
        match name.as_str() {
            "color" => {
                if let Some(color) = parse_color(value) {
                    style.color = color;
                }
            }
            "background" | "background-color" => {
                if let Some(color) = parse_color(value) {
                    style.background = Some(color);
                }
            }
            "font-size" => {
                if let Some(size) = parse_px(value) {
                    style.font_size = size.clamp(6.0, 96.0);
                }
            }
            "font-weight" => {
                style.bold = value == "bold"
                    || value == "bolder"
                    || value
                        .parse::<u32>()
                        .map(|weight| weight >= 600)
                        .unwrap_or(false);
            }
            "text-decoration" => {
                if value.contains("underline") {
                    style.underline = true;
                } else if value == "none" {
                    style.underline = false;
                }
            }
            "display" => match value.as_str() {
                "none" => style.display = Display::None,
                "block" => style.display = Display::Block,
                "inline" | "inline-block" => style.display = Display::Inline,
                _ => {}
            },
            "margin" => {
                if value.split_whitespace().any(|part| part == "auto") {
                    style.margin_auto = true;
                }
                let sides = parse_box(value);
                style.margin_top = sides[0];
                style.margin_right = sides[1];
                style.margin_bottom = sides[2];
                style.margin_left = sides[3];
            }
            "max-width" => style.max_width = parse_px(value).map(|width| width as i32),
            "text-align" => match value.as_str() {
                "center" => style.align = Align::Center,
                "right" => style.align = Align::Right,
                "left" | "start" => style.align = Align::Left,
                _ => {}
            },
            "margin-top" => style.margin_top = parse_px(value).unwrap_or(0.0) as i32,
            "margin-bottom" => style.margin_bottom = parse_px(value).unwrap_or(0.0) as i32,
            "margin-left" => style.margin_left = parse_px(value).unwrap_or(0.0) as i32,
            "margin-right" => style.margin_right = parse_px(value).unwrap_or(0.0) as i32,
            "padding" => {
                let sides = parse_box(value);
                style.padding_top = sides[0];
                style.padding_right = sides[1];
                style.padding_bottom = sides[2];
                style.padding_left = sides[3];
            }
            "padding-top" => style.padding_top = parse_px(value).unwrap_or(0.0) as i32,
            "padding-bottom" => style.padding_bottom = parse_px(value).unwrap_or(0.0) as i32,
            "padding-left" => style.padding_left = parse_px(value).unwrap_or(0.0) as i32,
            "padding-right" => style.padding_right = parse_px(value).unwrap_or(0.0) as i32,
            _ => {}
        }
    }
}

fn parse_box(value: &str) -> [i32; 4] {
    let parts = value
        .split_whitespace()
        .filter_map(parse_px)
        .map(|size| size as i32)
        .collect::<Vec<_>>();
    match parts.as_slice() {
        [] => [0, 0, 0, 0],
        [all] => [*all, *all, *all, *all],
        [vertical, horizontal] => [*vertical, *horizontal, *vertical, *horizontal],
        [top, horizontal, bottom] => [*top, *horizontal, *bottom, *horizontal],
        [top, right, bottom, left, ..] => [*top, *right, *bottom, *left],
    }
}

fn parse_px(value: &str) -> Option<f32> {
    let value = value.trim();
    if let Some(px) = value.strip_suffix("px") {
        return px.trim().parse().ok();
    }
    if let Some(rem) = value.strip_suffix("rem") {
        return rem.trim().parse::<f32>().ok().map(|size| size * 16.0);
    }
    if let Some(em) = value.strip_suffix("em") {
        return em.trim().parse::<f32>().ok().map(|size| size * 16.0);
    }
    value.parse().ok()
}

fn parse_color(value: &str) -> Option<Color> {
    let value = value.trim().to_ascii_lowercase();

    if let Some(hex) = value.strip_prefix('#') {
        if !hex.is_ascii() {
            return None;
        }
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Color::rgb(r, g, b))
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Color::rgb(r, g, b))
            }
            _ => None,
        };
    }

    if let Some(inner) = value.strip_prefix("rgb(").and_then(|v| v.strip_suffix(')')) {
        let parts = inner
            .split(',')
            .filter_map(|part| part.trim().parse::<u8>().ok())
            .collect::<Vec<_>>();
        if parts.len() >= 3 {
            return Some(Color::rgb(parts[0], parts[1], parts[2]));
        }
        return None;
    }

    match value.as_str() {
        "black" => Some(BLACK),
        "white" => Some(WHITE),
        "red" => Some(Color::rgb(200, 0, 0)),
        "green" => Some(Color::rgb(0, 128, 0)),
        "blue" => Some(Color::rgb(0, 0, 200)),
        "gray" | "grey" => Some(Color::rgb(128, 128, 128)),
        "orange" => Some(Color::rgb(255, 165, 0)),
        "yellow" => Some(Color::rgb(255, 255, 0)),
        "transparent" => None,
        _ => None,
    }
}

/// Defaults that belong to an element, applied after the parent style.
pub fn apply_tag_defaults(style: &mut Style, tag: &str) {
    match tag {
        "body" => {
            style.margin_top = 8;
            style.margin_right = 8;
            style.margin_bottom = 8;
            style.margin_left = 8;
        }
        "h1" => {
            style.font_size = 32.0;
            style.bold = true;
            style.margin_top = 21;
            style.margin_bottom = 21;
        }
        "h2" => {
            style.font_size = 24.0;
            style.bold = true;
            style.margin_top = 19;
            style.margin_bottom = 19;
        }
        "h3" => {
            style.font_size = 18.7;
            style.bold = true;
            style.margin_top = 18;
            style.margin_bottom = 18;
        }
        "h4" => {
            style.font_size = 16.0;
            style.bold = true;
            style.margin_top = 15;
            style.margin_bottom = 15;
        }
        "h5" => {
            style.font_size = 13.3;
            style.bold = true;
            style.margin_top = 12;
            style.margin_bottom = 12;
        }
        "h6" => {
            style.font_size = 10.7;
            style.bold = true;
            style.margin_top = 10;
            style.margin_bottom = 10;
        }
        "p" => {
            style.margin_top = 16;
            style.margin_bottom = 16;
        }
        "ul" | "ol" => {
            style.margin_top = 16;
            style.margin_bottom = 16;
            style.padding_left = 32;
        }
        "li" => {
            style.margin_top = 3;
            style.margin_bottom = 3;
        }
        "a" => {
            style.color = LINK;
            style.underline = true;
        }
        "strong" | "b" => style.bold = true,
        "hr" => {
            style.margin_top = 8;
            style.margin_bottom = 8;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comment_does_not_hide_the_next_rule() {
        let rules = parse_rules("/* a { color: red } */ p { color: blue }");
        assert_eq!(rules.len(), 1);
        assert!(matches!(&rules[0].selector, Selector::Tag(tag) if tag == "p"));
    }

    #[test]
    fn bad_hex_does_not_panic() {
        assert_eq!(parse_color("#é1"), None);
        assert_eq!(parse_color("#aéaab"), None);
    }

    #[test]
    fn transparent_is_not_a_color() {
        assert_eq!(parse_color("transparent"), None);
    }
}

pub fn is_inline_tag(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "span"
            | "b"
            | "strong"
            | "i"
            | "em"
            | "u"
            | "small"
            | "code"
            | "label"
            | "br"
            | "img"
            | "sub"
            | "sup"
            | "time"
    )
}
