use lumink_language_go::Go;
use lumink_test_support::{
    fixtures::inputs,
    lsp::{self, Lengths},
};

#[test]
fn complete_public_semantic_streams_match_the_upstream_server() {
    for input in inputs(env!("CARGO_MANIFEST_DIR"), "", &["go"]) {
        lsp::compare(&mut Go, &input, "gopls", Lengths::SingleLine);
    }
}
