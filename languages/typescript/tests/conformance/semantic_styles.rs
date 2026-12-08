use crate::support;

use std::ops::Range;

use lumink_core::{Mode, Selector, Style, StyledSpan, Theme, compose, tokenize};
use lumink_language_typescript::TypeScript;
use lumink_test_support::palette;
use support::highlight_roles;

const SOURCE: &str = include_str!("../inputs/witnesses/semantic-styles.ts");

fn name_range(marker: &str, name: &str) -> Range<usize> {
    let start = SOURCE.find(marker).unwrap() + marker.rfind(name).unwrap();
    start..start + name.len()
}

fn byte_styles(spans: Vec<StyledSpan>) -> Vec<Style> {
    spans
        .into_iter()
        .flat_map(|span| std::iter::repeat_n(span.style, span.range.len()))
        .collect()
}

fn generic_theme() -> Theme<'static> {
    Theme {
        document_style: palette::style("base").into(),
        styles: palette::SYNTAX_KEYS
            .iter()
            .filter(|&&name| !matches!(name, "function.builtin" | "type.class.definition"))
            .map(|&name| (name, palette::style(name).into()))
            .collect(),
        ..Theme::default()
    }
}

#[test]
fn explicit_rules_style_only_the_witnessed_calls_and_declaration() {
    let document = tokenize(&mut TypeScript::default(), SOURCE, Mode::Combined).unwrap();
    let mut theme = generic_theme();
    let mut expected = byte_styles(compose(&document, &theme).unwrap());
    for (marker, name, style) in [
        ("Array.isArray", "isArray", "function.builtin"),
        ("BigInt(1)", "BigInt", "function.builtin"),
        ("class Box", "Box", "type.class.definition"),
    ] {
        expected[name_range(marker, name)].fill(palette::style(style));
    }

    // This control supplies the three witnessed rules explicitly.
    theme.semantic_rules = vec![
        (
            Selector::parse("method.defaultLibrary").unwrap(),
            palette::style("function.builtin").into(),
        ),
        (
            Selector::parse("function.defaultLibrary").unwrap(),
            palette::style("function.builtin").into(),
        ),
        (
            Selector::parse("class.declaration").unwrap(),
            palette::style("type.class.definition").into(),
        ),
    ];

    // Every other byte, including local calls, shadowed names, and the class
    // reference, must keep its original style. Both renders use the same tokens.
    assert_eq!(byte_styles(compose(&document, &theme).unwrap()), expected);
}

#[test]
fn default_mapping_styles_only_the_witnessed_calls_and_declaration() {
    let document = tokenize(&mut TypeScript::default(), SOURCE, Mode::Combined).unwrap();
    let mut theme = generic_theme();
    let mut expected = byte_styles(compose(&document, &theme).unwrap());
    for (marker, name, style) in [
        ("Array.isArray", "isArray", "function.builtin"),
        ("BigInt(1)", "BigInt", "function.builtin"),
        ("class Box", "Box", "type.class.definition"),
    ] {
        expected[name_range(marker, name)].fill(palette::style(style));
    }
    for name in ["function.builtin", "type.class.definition"] {
        theme.styles.insert(name, palette::style(name).into());
    }
    assert_eq!(byte_styles(compose(&document, &theme).unwrap()), expected);
}

#[test]
fn default_mapping_distinguishes_builtin_methods() {
    let range = name_range("Array.isArray", "isArray");
    let roles = highlight_roles(SOURCE, palette::SYNTAX_KEYS);
    let actual = roles
        .iter()
        .find(|(span, _)| span.start <= range.start && span.end >= range.end)
        .map(|(_, role)| *role);
    assert_eq!(actual, Some("function.builtin"), "Array.isArray");
}

#[test]
fn default_mapping_distinguishes_builtin_functions() {
    let range = name_range("BigInt(1)", "BigInt");
    let roles = highlight_roles(SOURCE, palette::SYNTAX_KEYS);
    let actual = roles
        .iter()
        .find(|(span, _)| span.start <= range.start && span.end >= range.end)
        .map(|(_, role)| *role);
    assert_eq!(actual, Some("function.builtin"), "BigInt(1)");
}

#[test]
fn default_mapping_distinguishes_class_declarations() {
    let range = name_range("class Box", "Box");
    let roles = highlight_roles(SOURCE, palette::SYNTAX_KEYS);
    let actual = roles
        .iter()
        .find(|(span, _)| span.start <= range.start && span.end >= range.end)
        .map(|(_, role)| *role);
    assert_eq!(actual, Some("type.class.definition"), "class Box");
}

#[test]
fn compiled_tokyo_night_distinguishes_a_parameter_declaration_and_reference() {
    let source = "function double(value: number) { return value * 2; }";
    let document = tokenize(&mut TypeScript::default(), source, Mode::Combined).unwrap();
    const THEME: &[u8] = lumink_themes::tokyo_night();
    let mut theme = lumink_core::Theme::from_bytes(THEME).unwrap();
    let gold = [0xe0, 0xaf, 0x68, 255];
    let gray = [0xd9, 0xd4, 0xcd, 255];
    let syntax_parameter = [0xc0, 0xca, 0xf5, 255];
    for expected in [[gold, gray], [syntax_parameter, syntax_parameter]] {
        let styles = byte_styles(
            theme
                .prepare(document.metadata())
                .compose(&document)
                .unwrap(),
        );
        for (range, color) in [(16..21, expected[0]), (40..45, expected[1])] {
            assert_eq!(&source[range.clone()], "value");
            assert!(styles[range].iter().all(|s| s.foreground == Some(color)));
        }
        theme.semantic_rules.clear();
    }
}
