//! Parser contexts and lexical leaves for the bundled VS Code Go scopes.
//!
//! The native AST identifies declarations, types, parameters and expressions.
//! Original lexer ranges preserve comments, whitespace and literal spelling.
//! No TextMate grammar is interpreted or loaded during highlighting.

mod lexical;
mod roles;

use gosyn::ast::File;
use gosyn::token::{LitKind, Operator, Token};
use lumink_core::{InvalidOutput, VscodeSyntax, VscodeSyntaxBuilder};

use crate::collect::SourceToken;

use roles::{NameRole, Roles};

type Scopes = &'static [&'static str];

#[derive(Clone, Copy, PartialEq)]
enum LinePrefix {
    Empty,
    Branch,
    Other,
}

pub(super) struct Projection {
    roles: Roles,
    builder: VscodeSyntaxBuilder,
    import_group: bool,
    after_import: bool,
    line_prefix: LinePrefix,
    line_cursor: usize,
    address_chain_end: u32,
}

impl Projection {
    pub(super) fn collect(file: &File) -> Self {
        Self {
            roles: Roles::collect(file),
            builder: VscodeSyntaxBuilder::new(),
            import_group: false,
            after_import: false,
            line_prefix: LinePrefix::Empty,
            line_cursor: 0,
            address_chain_end: 0,
        }
    }

    pub(super) fn begin_tokens(&mut self, source: &str) {
        self.builder
            .push_layer(0..source.len() as u32, &["source.go"]);
    }

    pub(super) fn token(&mut self, source: &str, original: SourceToken<'_>, import_string: bool) {
        let token = original.lexical;
        let (start, end) = (original.start, original.end);
        if source[self.line_cursor..start as usize].contains(['\r', '\n']) {
            self.line_prefix = LinePrefix::Empty;
        }
        self.line_cursor = end as usize;
        let prefix = self.line_prefix;
        self.line_prefix = if prefix == LinePrefix::Empty
            && matches!(
                token.token,
                Token::Keyword(
                    gosyn::token::Keyword::Break
                        | gosyn::token::Keyword::Goto
                        | gosyn::token::Keyword::Continue
                )
            ) {
            LinePrefix::Branch
        } else {
            LinePrefix::Other
        };
        let text = &source[start as usize..end as usize];
        match &token.token {
            Token::Comment(_) => lexical::comment(&mut self.builder, start, text),
            Token::Literal(LitKind::String | LitKind::Char, _) => {
                lexical::string(&mut self.builder, start, text, import_string);
            }
            Token::Literal(LitKind::Integer | LitKind::Float | LitKind::Imag, _) => {
                lexical::number(&mut self.builder, start, text);
            }
            Token::Literal(LitKind::Ident, name) => {
                let role = self.roles.names.get(&token.start).copied();
                let scopes = match role {
                    Some(NameRole::Label) => {
                        lexical::label(source, start as usize, end as usize, prefix)
                    }
                    Some(NameRole::Call) => {
                        let follows = &source[end as usize..];
                        if follows.starts_with(['(', '[']) {
                            lexical::callee(name, &source[..start as usize])
                        } else {
                            lexical::identifier(name)
                        }
                    }
                    Some(role) => role.scopes(name),
                    None => lexical::identifier(name),
                };
                let end = if matches!(role, Some(NameRole::Receiver)) {
                    let whitespace = source[end as usize..]
                        .bytes()
                        .take_while(u8::is_ascii_whitespace)
                        .count();
                    end + whitespace as u32
                } else {
                    end
                };
                self.builder.push_layer(start..end, scopes);
            }
            Token::Keyword(keyword) => {
                self.builder
                    .push_layer(start..end, lexical::keyword(*keyword));
                self.after_import = *keyword == gosyn::token::Keyword::Import;
                return;
            }
            Token::Operator(operator) => {
                let scopes = if self.after_import && *operator == Operator::ParenLeft {
                    self.import_group = true;
                    &["punctuation.definition.imports.begin.bracket.round.go"][..]
                } else if self.import_group && *operator == Operator::ParenRight {
                    self.import_group = false;
                    &["punctuation.definition.imports.end.bracket.round.go"][..]
                } else {
                    let operator_end = if matches!(operator, Operator::Star | Operator::And) {
                        if start >= self.address_chain_end {
                            let remaining = source[end as usize..]
                                .bytes()
                                .take_while(|byte| matches!(byte, b'*' | b'&'))
                                .count();
                            self.address_chain_end = end + remaining as u32;
                        }
                        self.address_chain_end
                    } else {
                        end
                    };
                    lexical::operator(*operator, source, start as usize, operator_end as usize)
                };
                self.builder.push_layer(start..end, scopes);
            }
        }
        self.after_import = false;
    }

    pub(super) fn finish(self, source: &str) -> Result<VscodeSyntax, InvalidOutput> {
        drop(self.roles);
        self.builder.finish(source)
    }
}
