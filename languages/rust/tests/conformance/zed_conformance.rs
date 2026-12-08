use crate::support;
use lumink_test_support::fixtures::inputs;

#[test]
fn compares_full_zed_captures_and_identical_semantic_overlays() {
    for input in inputs(env!("CARGO_MANIFEST_DIR"), "", &["rs"]) {
        let name = input.name.trim_end_matches(".rs");
        let (syntax, combined) = support::compare(&input.source, &input.read("zed", "json"));
        lumink_test_support::assert_snapshot!(format!("{name}_syntax"), syntax);
        lumink_test_support::assert_snapshot!(format!("{name}_combined"), combined);
    }
}
