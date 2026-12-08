//! Comment directives and type-hint syntax.

use super::Projection;
use super::lexical::Scopes;
use super::range;
use ruff_text_size::{TextRange, TextSize};

impl Projection<'_> {
    pub(super) fn comment(&mut self, span: TextRange) {
        let mut start = span.start();
        while start < span.end() {
            let remaining = TextRange::new(start, span.end());
            match self.typehint_comment(remaining) {
                Some(end) => start = end,
                None => {
                    self.ordinary_comment(remaining);
                    break;
                }
            }
        }
    }

    pub(super) fn ordinary_comment(&mut self, span: TextRange) {
        self.layer(span, &["comment.line.number-sign.python"]);
        self.layer(
            TextRange::new(span.start(), span.start() + TextSize::new(1)),
            &["punctuation.definition.comment.python"],
        );
        let text = self.text(span);
        let mut tags = Vec::new();
        for word in ["NOTE", "XXX", "HACK", "FIXME", "BUG", "TODO"] {
            for (offset, _) in text.match_indices(word) {
                let before = text[..offset].chars().next_back();
                let after = text[offset + word.len()..].chars().next();
                if !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                    && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
                {
                    tags.push(range(
                        u32::from(span.start()) + offset as u32,
                        u32::from(span.start()) + (offset + word.len()) as u32,
                    ));
                }
            }
        }
        for tag in tags {
            self.layer(tag, &["keyword.codetag.notation.python"]);
        }
    }

    pub(super) fn typehint_comment(&mut self, span: TextRange) -> Option<TextSize> {
        let source = self.source;
        let start = u32::from(span.start());
        let text = &source[start as usize..u32::from(span.end()) as usize];
        let directive = text[1..].trim_start();
        let content = directive.strip_prefix("type:")?;
        let content = content.trim_start();
        if content.is_empty() || content.starts_with('#') {
            return None;
        }
        let content_start = text.len() - content.len();
        let directive_start = content_start - (directive.len() - content.len());
        let end = text[content_start..]
            .find('#')
            .map_or(text.len(), |offset| content_start + offset);
        self.layer(
            range(start, start + end as u32),
            &[
                "comment.line.number-sign.python",
                "meta.typehint.comment.python",
            ],
        );
        self.layer(
            range(
                start + directive_start as u32,
                start + directive_start as u32 + 5,
            ),
            &["comment.typehint.directive.notation.python"],
        );
        let mut cursor = content_start;
        while cursor < end {
            let first = text[cursor..].chars().next().unwrap_or(' ');
            let begin = cursor;
            let scopes: Scopes = if first.is_alphabetic() || first == '_' {
                cursor += first.len_utf8();
                while cursor < end {
                    let next = text[cursor..].chars().next().unwrap_or(' ');
                    if !next.is_alphanumeric() && next != '_' {
                        break;
                    }
                    cursor += next.len_utf8();
                }
                let word = &text[begin..cursor];
                if begin == content_start && word == "ignore" && text[cursor..end].trim().is_empty()
                {
                    &["comment.typehint.ignore.notation.python"]
                } else if !text[..begin].ends_with('.')
                    && matches!(
                        word,
                        "bool"
                            | "bytes"
                            | "float"
                            | "int"
                            | "object"
                            | "str"
                            | "List"
                            | "Dict"
                            | "Iterable"
                            | "Sequence"
                            | "Set"
                            | "FrozenSet"
                            | "Callable"
                            | "Union"
                            | "Tuple"
                            | "Any"
                            | "None"
                    )
                {
                    &["comment.typehint.type.notation.python"]
                } else {
                    &["comment.typehint.variable.notation.python"]
                }
            } else if text[cursor..].starts_with("->") {
                cursor += 2;
                &["comment.typehint.punctuation.notation.python"]
            } else if "[](),.=*".contains(first) {
                cursor += 1;
                &["comment.typehint.punctuation.notation.python"]
            } else {
                cursor += first.len_utf8();
                &[]
            };
            self.layer(range(start + begin as u32, start + cursor as u32), scopes);
        }
        Some(TextSize::new(start + end as u32))
    }
}
