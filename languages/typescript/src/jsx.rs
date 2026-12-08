//! Source-backed JSX name parts and character references shared by syntax views.

use swc_next_ecma_ast::Span;

pub(super) fn names(source: &str, span: Span, mut emit: impl FnMut(Span, &str)) {
    let text = &source[span.start as usize..span.end as usize];
    let mut start = span.start;
    for part in text.split(['.', ':']) {
        let name = part.trim();
        let leading = part.len() - part.trim_start().len();
        if !name.is_empty() {
            emit(
                Span::new(
                    start + leading as u32,
                    start + leading as u32 + name.len() as u32,
                ),
                name,
            );
        }
        start += part.len() as u32 + 1;
    }
}

pub(super) fn entities(source: &str, span: Span, mut emit: impl FnMut(Span)) {
    let text = &source[span.start as usize..span.end as usize];
    let mut start = None;
    for (offset, ch) in text.char_indices() {
        match ch {
            '&' => start = Some(offset),
            ';' => {
                if let Some(begin) = start.take().filter(|&begin| offset > begin + 1) {
                    emit(Span::new(
                        span.start + begin as u32,
                        span.start + offset as u32 + 1,
                    ));
                }
            }
            ch if ch.is_ascii_alphanumeric() || ch == '#' => {}
            _ => start = None,
        }
    }
}
