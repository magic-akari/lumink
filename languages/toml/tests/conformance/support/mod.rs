use lumink_core::{LanguageMetadata, SemanticToken};
use lumink_test_support::lsp::{self, Lengths};
use std::path::Path;

pub fn oracle_tokens(source: &str, path: &Path, metadata: &LanguageMetadata) -> Vec<SemanticToken> {
    let record = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    lsp::decode(source, &record, metadata, Lengths::Multiline).tokens
}
