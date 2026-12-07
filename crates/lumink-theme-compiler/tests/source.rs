#![cfg(feature = "source")]

use lumink_theme_compiler::ThemeSource;

#[test]
fn rejects_invalid_values_and_unknown_source_fields() {
    for json in [
        r#"{"name":"Day","document":{},"syntax":{},"schemaVersion":1}"#,
        r#"{"document":{},"syntax":{}}"#,
        r#"{"name":"  ","document":{},"syntax":{}}"#,
        r##"{"name":"Day","document":"#fff","syntax":{}}"##,
        r#"{"name":"Day","document":{},"syntax":{"string":{"italics":true}}}"#,
        r#"{"name":"Day","document":{},"syntax":{},"semantic":{"*":"red"}}"#,
        r#"{"name":"Day","document":{},"syntax":{},"semantic":{"*":{"fontStyle":"italic"}}}"#,
        r#"{"name":"Day","document":{},"syntax":{},"semantic":[]}"#,
    ] {
        assert!(ThemeSource::from_json(json.as_bytes()).is_err());
    }
}

#[test]
fn selector_shorthand_only_sets_foreground_and_preserves_rule_order() {
    let short = br##"{"name":"Day","document":{},"syntax":{"comment":"#abc8"},"semantic":{"variable.readonly":"#123","variable.static":{"foreground":null,"bold":false}}}"##;
    let long = br##"{"name":"Day","document":{},"syntax":{"comment":{"foreground":"#aabbcc88"}},"semantic":{"variable.readonly":{"foreground":"#112233"},"variable.static":{"foreground":null,"bold":false}}}"##;
    let source = ThemeSource::from_json(short).unwrap();
    let expanded = ThemeSource::from_json(long).unwrap();
    assert_eq!(source.compile().unwrap(), expanded.compile().unwrap());
    let json: serde_json::Value = serde_json::from_str(&expanded.to_json().unwrap()).unwrap();
    assert_eq!(json["syntax"]["comment"], "#aabbcc88");
    assert_eq!(json["semantic"]["variable.readonly"], "#112233");
    assert_eq!(
        ThemeSource::from_json(expanded.to_json().unwrap().as_bytes()).unwrap(),
        source
    );
}

#[test]
fn authored_sources_use_the_same_contract_for_json_and_binary() {
    use lumink_core::{StylePatch, SyntaxMode};

    let source = ThemeSource::default();
    assert!(source.compile().is_err());
    assert!(source.to_json().is_err());
    for mode in [SyntaxMode::Zed, SyntaxMode::Vscode] {
        let mut source = ThemeSource {
            name: "Authored".into(),
            syntax_mode: mode,
            ..ThemeSource::default()
        };
        source
            .styles
            .insert("invalid selector >".into(), StylePatch::default());
        assert!(source.compile().is_err());
        assert!(source.to_json().is_err());
    }
    for selectors in [vec!["variable..readonly"], vec!["variable", "variable"]] {
        let source = ThemeSource {
            name: "Authored".into(),
            semantic_rules: selectors
                .into_iter()
                .map(|s| (s.into(), StylePatch::default()))
                .collect(),
            ..ThemeSource::default()
        };
        assert!(source.compile().is_err());
        assert!(source.to_json().is_err());
    }
}
