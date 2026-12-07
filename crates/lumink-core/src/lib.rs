//! Collect validated syntax and semantic tokens from a language implementation.

mod document;
mod language;
mod style;
mod syntax;
mod tokens;

pub use document::{
    InvalidOutput, TokenizeError, TokenizedDocument, tokenize, tokenize_semantic,
    tokenize_with_syntax,
};
pub use language::{Language, LanguageMetadata, Legend, SemanticFallback};
pub use style::{ColorPatch, Style, StylePatch};
pub use syntax::{SyntaxMode, VscodeSyntax, VscodeSyntaxBuilder};
pub use tokens::{ByteRange, Capture, CaptureId, Mode, SemanticToken, TokenStreams, TokenTypeId};
