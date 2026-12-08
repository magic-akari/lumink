use crate::support::assert_lsp;
use lumink_language_typescript::TypeScript;
use lumink_test_support::fixtures::inputs;

#[test]
fn complete_native_typescript_results_match_the_single_file_corpus() {
    for group in ["semantic", "roles"] {
        for input in inputs(env!("CARGO_MANIFEST_DIR"), group, &["ts"]) {
            assert_lsp(
                TypeScript::without_builtins(),
                &input.source,
                &input.read("tsgo", "json"),
            );
        }
    }
}
