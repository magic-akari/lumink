use lumink_language_toml::Toml;
use lumink_test_support::{
    fixtures::inputs,
    lsp::{self, Lengths},
};

#[test]
fn complete_public_semantic_streams_match_the_upstream_server() {
    for input in inputs(env!("CARGO_MANIFEST_DIR"), "", &["toml"]) {
        lsp::compare(&mut Toml, &input, "tombi", Lengths::Multiline);
    }
}
