//! Apply AST refinements and lexical leaves to original parser tokens.

use super::Projection;
use super::lexical;
use super::lexical::Scopes;
use ruff_python_ast::token::{Token, TokenKind};
use ruff_text_size::{Ranged, TextRange, TextSize};

impl Projection<'_> {
    pub(super) fn lexical(&mut self) {
        let mut generator = false;
        for &token in self.index.tokens {
            if token.range().is_empty() {
                continue;
            }
            let span = token.range();
            if token.kind() == TokenKind::For {
                generator = true;
            }
            if token.kind() == TokenKind::In && generator {
                self.leaf(span, &["keyword.control.flow.python"]);
                generator = false;
            }
            if let Some(scopes) = self.leaves.get(&span) {
                self.layer(span, scopes);
                continue;
            }
            match token.kind() {
                TokenKind::String => self.string(span, self.docstrings.contains(&span)),
                TokenKind::Comment => self.comment(span),
                TokenKind::Int | TokenKind::Float | TokenKind::Complex => self.number(token),
                TokenKind::FStringStart | TokenKind::FStringMiddle | TokenKind::FStringEnd => {}
                TokenKind::Semi
                    if self.source[u32::from(token.end()) as usize..].starts_with(['\r', '\n'])
                        || token.end() == TextSize::of(self.source) =>
                {
                    self.layer(span, &["invalid.deprecated.semicolon.python"]);
                }
                _ => self.layer(span, lexical::classify(token.kind(), self.text(span))),
            }
        }
    }

    pub(super) fn number(&mut self, token: Token) {
        let text = self.text(token.range());
        let scopes: Scopes = if text.starts_with("0x") || text.starts_with("0X") {
            &["constant.numeric.hex.python"]
        } else if text.starts_with("0o") || text.starts_with("0O") {
            &["constant.numeric.oct.python"]
        } else if text.starts_with("0b") || text.starts_with("0B") {
            &["constant.numeric.bin.python"]
        } else if text.contains(['.', 'e', 'E']) {
            &["constant.numeric.float.python"]
        } else {
            &["constant.numeric.dec.python"]
        };
        self.layer(token.range(), scopes);
        if matches!(
            scopes[0],
            "constant.numeric.hex.python"
                | "constant.numeric.oct.python"
                | "constant.numeric.bin.python"
        ) {
            self.layer(
                TextRange::new(token.start(), token.start() + TextSize::new(2)),
                &["storage.type.number.python"],
            );
        }
        if token.kind() == TokenKind::Complex {
            self.layer(
                TextRange::new(token.end() - TextSize::new(1), token.end()),
                &["storage.type.imaginary.number.python"],
            );
        }
    }
}
