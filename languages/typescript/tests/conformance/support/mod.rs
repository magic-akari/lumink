use std::{collections::BTreeMap, ops::Range};

use lumink_core::{Mode, Theme, compose, tokenize};
use lumink_language_typescript::TypeScript;

use lumink_test_support::palette;

pub use lumink_test_support::fixtures::sha256;

pub fn assert_lsp<L: lumink_core::Language>(mut language: L, source: &str, reference: &str)
where
    L::Error: std::fmt::Debug,
{
    use lumink_core::{
        PositionEncoding, SyntaxMode, encode_semantic_tokens, tokenize_semantic,
        tokenize_with_syntax,
    };
    let record: serde_json::Value = serde_json::from_str(reference).unwrap();
    assert_eq!(record["sourceHash"], sha256(source));
    let strings = |field: &str| {
        record["legend"][field]
            .as_array()
            .unwrap()
            .iter()
            .map(|value| value.as_str().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        strings("tokenTypes"),
        language.metadata().legend.token_types
    );
    assert_eq!(
        strings("tokenModifiers"),
        language.metadata().legend.token_modifiers
    );
    let expected = record["result"]["data"]
        .as_array()
        .map_or_else(Vec::new, |data| {
            data.iter()
                .map(|value| u32::try_from(value.as_u64().unwrap()).unwrap())
                .collect::<Vec<_>>()
        });
    assert!(record["result"].is_null() || record["result"]["data"].is_array());
    let semantic = tokenize_semantic(&mut language, source).unwrap();
    assert_eq!(
        encode_semantic_tokens(&semantic, PositionEncoding::Utf16).unwrap(),
        expected
    );
    for syntax in [SyntaxMode::Zed, SyntaxMode::Vscode] {
        let document = tokenize_with_syntax(&mut language, source, Mode::Combined, syntax).unwrap();
        assert_eq!(document.semantic_tokens(), semantic.semantic_tokens());
        assert_eq!(
            encode_semantic_tokens(&document, PositionEncoding::Utf16).unwrap(),
            expected
        );
    }
}

pub fn highlight_roles<'a>(source: &str, roles: &[&'a str]) -> Vec<(Range<usize>, &'a str)> {
    // The caller chooses a full or deliberately sparse theme independently of
    // expected output. Decode only after the real composition pipeline runs.
    let styles: BTreeMap<_, _> = roles
        .iter()
        .map(|&role| (role, palette::style(role)))
        .collect();
    let theme = Theme {
        document_style: palette::style("base").into(),
        styles: styles
            .into_iter()
            .map(|(name, style)| (name, style.into()))
            .collect(),
        ..Theme::default()
    };
    let document = tokenize(&mut TypeScript::default(), source, Mode::Combined).unwrap();
    compose(&document, &theme)
        .unwrap()
        .into_iter()
        .filter_map(|span| {
            if span.style == theme.base_style() {
                return None;
            }
            let role = roles
                .iter()
                .copied()
                .find(|role| palette::style(role) == span.style)
                .expect("composed style must belong to the diagnostic palette");
            Some((span.range, role))
        })
        .collect()
}
