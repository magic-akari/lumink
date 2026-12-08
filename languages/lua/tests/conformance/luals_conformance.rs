use lumink_test_support::{
    fixtures::inputs,
    lsp::{self, Lengths},
};

#[test]
fn complete_public_semantic_streams_match_the_upstream_server() {
    for input in inputs(env!("CARGO_MANIFEST_DIR"), "", &["lua"]) {
        lsp::compare(
            &mut super::support::language(&input.name),
            &input,
            "luals",
            Lengths::ClampToLine,
        );
    }
}
