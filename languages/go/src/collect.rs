//! Resolve declaration facts, collect selected syntax roles, then project tokens.

use gosyn::LexicalToken;
use gosyn::ast::File;
use lumink_core::{Mode, SemanticToken, SyntaxMode, TokenStreams};

use crate::{GoError, context::TypeContext, semantic, syntax, vscode};

/// Original lexer identity with its range converted to UTF-8 exactly once.
#[derive(Clone, Copy)]
pub(super) struct SourceToken<'a> {
    pub(super) lexical: &'a LexicalToken,
    pub(super) start: u32,
    pub(super) end: u32,
}

/// Convert native scalar positions without a position table for ASCII input.
pub(super) enum SourceOffsets {
    Ascii,
    Unicode(Vec<u32>),
}

impl SourceOffsets {
    fn new(source: &str) -> Self {
        if source.is_ascii() {
            Self::Ascii
        } else {
            Self::Unicode(
                source
                    .char_indices()
                    .map(|(offset, _)| offset as u32)
                    .chain(std::iter::once(source.len() as u32))
                    .collect(),
            )
        }
    }

    pub(super) fn byte(&self, scalar: usize) -> u32 {
        match self {
            Self::Ascii => scalar as u32,
            Self::Unicode(offsets) => offsets[scalar],
        }
    }
}

/// Binding evidence already queried by the semantic token projection.
#[derive(Clone, Copy, Default)]
pub(super) struct TokenFacts {
    pub(super) builtin: bool,
    pub(super) import_string: bool,
}

/// Select binding evidence needed by the chosen syntax vocabulary.
pub(super) trait TokenEvidence {
    const BUILTINS: bool = false;
    const IMPORTS: bool = false;
}

impl TokenEvidence for () {}

impl TokenEvidence for syntax::Projection {
    const BUILTINS: bool = true;
}

impl TokenEvidence for vscode::Projection {
    const IMPORTS: bool = true;
}

pub(super) fn collect(
    source: &str,
    mode: Mode,
    syntax: SyntaxMode,
) -> Result<TokenStreams, GoError> {
    u32::try_from(source.len()).map_err(|_| GoError::SourceTooLarge)?;
    let tokens =
        gosyn::tokenize_source(source).map_err(|error| GoError::Lexical(error.to_string()))?;
    match (mode, syntax) {
        (Mode::Standalone, _) => collect_selected::<()>(source, tokens),
        (Mode::Combined, SyntaxMode::Zed) => collect_selected::<syntax::Projection>(source, tokens),
        (Mode::Combined, SyntaxMode::Vscode) => {
            collect_selected::<vscode::Projection>(source, tokens)
        }
    }
}

fn collect_selected<S: SyntaxProjection>(
    source: &str,
    tokens: Vec<LexicalToken>,
) -> Result<TokenStreams, GoError> {
    let (facts, mut syntax) = {
        // The published parser accepts source rather than lexical tokens. Keep
        // lexical validation first so malformed input retains its error category.
        let file =
            gosyn::parse_source(source).map_err(|error| GoError::Parse(error.to_string()))?;
        let (facts, context) = semantic::analyze(&file);
        let syntax = S::collect(&file, &facts, context);
        // No AST identity or query state escapes into original-token projection.
        (facts, syntax)
    };
    // gosyn reports Unicode scalar positions. Preserve the original bytes,
    // including CRLF and non-ASCII identifiers, in both output streams.
    let offsets = SourceOffsets::new(source);
    syntax.begin_tokens(source, tokens.len());
    let mut semantic = semantic::Projection::new(source, &offsets, &facts);
    for lexical in &tokens {
        let token = SourceToken {
            lexical,
            start: offsets.byte(lexical.start),
            end: offsets.byte(lexical.end),
        };
        let facts = semantic.token::<S>(token);
        syntax.token(source, token, facts);
    }
    let semantic = semantic.finish();
    // Scope construction and token projection are complete. In particular,
    // TextMate scope normalization no longer needs any of these inventories.
    drop(facts);
    drop(offsets);
    drop(tokens);
    syntax.finish(source, semantic)
}

/// Only the chosen syntax vocabulary builds roles or materializes output.
trait SyntaxProjection: Sized + TokenEvidence {
    fn collect(file: &File, facts: &semantic::Facts, context: TypeContext) -> Self;
    fn begin_tokens(&mut self, _source: &str, _token_count: usize) {}
    fn token(&mut self, source: &str, token: SourceToken<'_>, facts: TokenFacts);
    fn finish(self, source: &str, semantic: Vec<SemanticToken>) -> Result<TokenStreams, GoError>;
}

impl SyntaxProjection for () {
    fn collect(_: &File, _: &semantic::Facts, _: TypeContext) {}

    fn token(&mut self, _: &str, _: SourceToken<'_>, _: TokenFacts) {}

    fn finish(self, _: &str, semantic: Vec<SemanticToken>) -> Result<TokenStreams, GoError> {
        Ok(TokenStreams::Standalone { semantic })
    }
}

impl SyntaxProjection for syntax::Projection {
    fn collect(file: &File, facts: &semantic::Facts, context: TypeContext) -> Self {
        Self::collect(file, facts, context)
    }

    fn begin_tokens(&mut self, _: &str, token_count: usize) {
        self.begin_tokens(token_count);
    }

    fn token(&mut self, _: &str, token: SourceToken<'_>, facts: TokenFacts) {
        self.token(token, facts.builtin);
    }

    fn finish(self, _: &str, semantic: Vec<SemanticToken>) -> Result<TokenStreams, GoError> {
        Ok(TokenStreams::Combined {
            captures: self.finish(),
            semantic,
        })
    }
}

impl SyntaxProjection for vscode::Projection {
    fn collect(file: &File, _: &semantic::Facts, context: TypeContext) -> Self {
        drop(context);
        Self::collect(file)
    }

    fn begin_tokens(&mut self, source: &str, _: usize) {
        self.begin_tokens(source);
    }

    fn token(&mut self, source: &str, token: SourceToken<'_>, facts: TokenFacts) {
        self.token(source, token, facts.import_string);
    }

    fn finish(self, source: &str, semantic: Vec<SemanticToken>) -> Result<TokenStreams, GoError> {
        Ok(TokenStreams::Vscode {
            syntax: self.finish(source).map_err(GoError::Syntax)?,
            semantic,
        })
    }
}
