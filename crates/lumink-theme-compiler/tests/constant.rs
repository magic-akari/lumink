use lumink_core::Theme;
use lumink_theme_compiler::constant::{self, Layout};

const SOURCE: &str = r##"{
    "semantic": {
        "*.readonly:typescript": { "underline": true },
        "variable.readonly": { "foreground": null, "bold": false },
        "variable": "#abcdef80"
    },
    "syntax": {
        "variable:javascript": { "foreground": null, "italic": false },
        "string": {},
        "\u0063omment": "#abc8",
        "attribute": {
            "foreground": "#123", "background": "#4567",
            "bold": true, "italic": false,
            "underline": true, "strikethrough": false
        }
    },
    "syntax.mode": "zed",
    "document": { "foreground": "#aBcDeF", "background": null },
    "na\u006de": "Unicode: \ud83c\udf19 / 夜 / \"quote\" \\ slash"
}"##;
const LAYOUT: Layout = constant::layout(SOURCE);
const BYTES: [u8; LAYOUT.bytes] =
    constant::compile::<{ LAYOUT.bytes }, { LAYOUT.entries }, { LAYOUT.text }>(SOURCE);

#[test]
fn const_binary_preserves_decoded_keys_patches_and_semantic_order() {
    let theme = Theme::from_bytes(&BYTES).unwrap();
    assert_eq!(&BYTES[..6], b"LTHM\x02\x00");
    assert!(theme.styles.contains_key("comment"));
    assert!(theme.styles.contains_key("variable:javascript"));
    assert_eq!(theme.semantic_rules[0].0.as_str(), "*.readonly:typescript");
    assert_eq!(theme.semantic_rules[2].0.as_str(), "variable");
    assert_eq!(theme.encode().unwrap(), BYTES);
}

#[cfg(feature = "source")]
#[test]
fn const_encoding_matches_the_existing_json_compiler() {
    let expected = lumink_theme_compiler::ThemeSource::from_json(SOURCE.as_bytes())
        .unwrap()
        .compile()
        .unwrap();
    assert_eq!(BYTES.as_slice(), expected);
}

#[test]
fn empty_maps_compile_without_scratch_storage() {
    const SOURCE: &str = r#"{"name":"Empty","document":{},"syntax":{},"semantic":{}}"#;
    const LAYOUT: Layout = constant::layout(SOURCE);
    const BYTES: [u8; LAYOUT.bytes] = constant::compile::<{ LAYOUT.bytes }, 0, 0>(SOURCE);
    assert_eq!(BYTES.len(), 16);
    Theme::from_bytes(&BYTES).unwrap();
}

#[test]
#[should_panic(expected = "theme name must be nonempty")]
fn unicode_whitespace_does_not_make_a_nonempty_name() {
    constant::layout(r#"{"name":"\u00a0\u2003\u3000","document":{},"syntax":{}}"#);
}

#[test]
#[should_panic(expected = "repeated theme style field")]
fn repeated_style_fields_are_rejected() {
    constant::layout(r#"{"name":"n","document":{"bold":true,"bold":false},"syntax":{}}"#);
}

#[test]
#[should_panic(expected = "repeated theme selector")]
fn escaped_and_literal_duplicate_selectors_are_rejected() {
    const SOURCE: &str = r#"{"name":"n","document":{},"syntax":{"a":{},"\u0061":{}}}"#;
    const LAYOUT: Layout = constant::layout(SOURCE);
    constant::compile::<{ LAYOUT.bytes }, { LAYOUT.entries }, { LAYOUT.text }>(SOURCE);
}

#[test]
#[should_panic(expected = "invalid theme selector")]
fn semantic_modifiers_use_the_runtime_validator() {
    const SOURCE: &str = r#"{"name":"n","document":{},"syntax":{},"semantic":{"*.a.a":{}}}"#;
    const LAYOUT: Layout = constant::layout(SOURCE);
    constant::compile::<{ LAYOUT.bytes }, { LAYOUT.entries }, { LAYOUT.text }>(SOURCE);
}

#[test]
#[should_panic(expected = "unpaired low surrogate")]
fn invalid_surrogates_in_metadata_are_not_ignored() {
    constant::layout(r#"{"name":"\udc00","document":{},"syntax":{}}"#);
}

#[test]
#[should_panic(expected = "unexpected token in theme JSON")]
fn trailing_object_commas_are_rejected() {
    constant::layout(r#"{"name":"n","document":{},"syntax":{},}"#);
}
