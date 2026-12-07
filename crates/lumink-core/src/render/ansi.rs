use std::fmt::Write;

use super::StyledDocument;
use crate::Style;

/// Render terminal truecolor and SGR attributes. ANSI colors use the RGB
/// channels of each color. Source control characters other than tabs and line
/// endings are replaced so source text cannot inject terminal commands.
#[must_use]
pub fn render_ansi(document: &StyledDocument<'_>) -> String {
    let mut ansi = String::with_capacity(document.source.len());
    let mut previous = Style::default();
    for (text, style) in document.segments() {
        transition(&mut ansi, previous, style);
        for ch in text.chars() {
            ansi.push(if ch.is_control() && !matches!(ch, '\t' | '\r' | '\n') {
                '\u{fffd}'
            } else {
                ch
            });
        }
        previous = style;
    }
    if previous.foreground.is_some()
        || previous.background.is_some()
        || [
            previous.bold,
            previous.italic,
            previous.underline,
            previous.strikethrough,
        ]
        .contains(&Some(true))
    {
        ansi.push_str("\x1b[0m");
    }
    ansi
}

fn transition(ansi: &mut String, previous: Style, next: Style) {
    let start = ansi.len();
    ansi.push_str("\x1b[");
    for (old, new, set, reset) in [
        (previous.foreground, next.foreground, 38, 39),
        (previous.background, next.background, 48, 49),
    ] {
        let rgb = |[r, g, b, _]: [u8; 4]| [r, g, b];
        if old.map(rgb) != new.map(rgb) {
            match new {
                Some([r, g, b, _]) => write!(ansi, "{set};2;{r};{g};{b};").unwrap(),
                None => write!(ansi, "{reset};").unwrap(),
            }
        }
    }
    for (old, new, on, off) in [
        (previous.bold, next.bold, "1;", "22;"),
        (previous.italic, next.italic, "3;", "23;"),
        (previous.underline, next.underline, "4;", "24;"),
        (previous.strikethrough, next.strikethrough, "9;", "29;"),
    ] {
        if (old == Some(true)) != (new == Some(true)) {
            ansi.push_str(if new == Some(true) { on } else { off });
        }
    }
    if ansi.ends_with(';') {
        ansi.pop();
        ansi.push('m');
    } else {
        ansi.truncate(start);
    }
}
