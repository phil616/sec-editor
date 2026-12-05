use std::path::Path;

use cpui::{Color, Font, Painter};
use cpui_render::FontSystem;

pub fn applies(path: Option<&Path>) -> bool {
    path.is_some_and(|path| {
        let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
        path.file_name().is_some_and(|name| name == ".env")
            || extension.eq_ignore_ascii_case("ini")
            || extension.eq_ignore_ascii_case("env")
    })
}

pub fn paint(
    p: &mut Painter<'_>,
    fonts: &FontSystem,
    font: Font,
    at: (f32, f32),
    line: &str,
    visible: std::ops::Range<usize>,
) {
    let theme = *p.theme();
    let dark = theme.is_dark();
    let comment = if dark { 0x8c9098 } else { 0x646772 };
    let name = if dark { 0xc77dbb } else { 0x871094 };
    let literal = if dark { 0x6aab73 } else { 0x057414 };
    let number = if dark { 0x2aacb8 } else { 0x1750eb };
    let operator = if dark { 0xcf8e6d } else { 0x0033b3 };

    // Draw tokens separately only when the line has LTR ordering. Keep complex bidirectional
    // lines and unusually long lines on the renderer's single-run path.
    if line.len() > 4096 || !line.is_ascii() {
        p.text(font, at, &line[visible], theme.foreground);
        return;
    }
    let trimmed = line.trim_start();
    if trimmed.starts_with(['#', ';']) {
        p.text(font, at, &line[visible], Color::hex(comment));
    } else if trimmed.starts_with('[') && trimmed.ends_with(']') {
        p.text(font, at, &line[visible], Color::hex(name));
    } else if let Some(equal) = line.find('=') {
        let (value, comment_start) = split_value(&line[equal + 1..]);
        let value = value.trim();
        let amount = if value.starts_with(['"', '\'']) {
            Color::hex(literal)
        } else if value.parse::<f64>().is_ok() {
            Color::hex(number)
        } else {
            theme.foreground
        };
        let end = comment_start.map_or(line.len(), |index| equal + 1 + index);
        let mut x = at.0;
        let mut byte = 0;
        for (text, color) in [
            (&line[..equal], Color::hex(name)),
            (&line[equal..equal + 1], Color::hex(operator)),
            (&line[equal + 1..end], amount),
            (&line[end..], Color::hex(comment)),
        ] {
            let end = byte + text.len();
            let from = visible.start.max(byte);
            let to = visible.end.min(end);
            byte = end;
            if from < to {
                let text = &line[from..to];
                p.text(font, (x, at.1), text, color);
                x += fonts.measure(font, text);
            }
        }
    } else {
        p.text(font, at, &line[visible], theme.foreground);
    }
}

fn split_value(value: &str) -> (&str, Option<usize>) {
    let mut quote = None;
    let mut escaped = false;
    let mut whitespace = true;
    for (index, ch) in value.char_indices() {
        if escaped {
            escaped = false;
        } else if ch == '\\' && quote == Some('"') {
            escaped = true;
        } else if quote.is_some() {
            if quote == Some(ch) {
                quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if matches!(ch, '#' | ';') && whitespace {
            return (&value[..index], Some(index));
        }
        whitespace = ch.is_whitespace();
    }
    (value, None)
}
