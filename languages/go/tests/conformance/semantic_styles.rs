use std::convert::Infallible;
use std::sync::OnceLock;

use lumink_core::{
    Language, LanguageMetadata, Legend, Mode, Selector, Style, Theme, TokenStreams, compose,
    tokenize,
};
use lumink_language_go::Go;

use lumink_test_support::palette;

struct WithoutDefaults;

impl Language for WithoutDefaults {
    type Error = Infallible;

    fn metadata(&self) -> &'static LanguageMetadata {
        static METADATA: OnceLock<LanguageMetadata> = OnceLock::new();
        METADATA.get_or_init(|| {
            let go = Go.metadata();
            LanguageMetadata {
                language: go.language,
                capture_names: go.capture_names,
                legend: Legend {
                    token_types: go.legend.token_types,
                    token_modifiers: go.legend.token_modifiers,
                },
                modes: go.modes,
                semantic_fallbacks: &[],
            }
        })
    }

    fn collect_tokens(&mut self, source: &str, mode: Mode) -> Result<TokenStreams, Self::Error> {
        Ok(Go.collect_tokens(source, mode).unwrap())
    }
}

fn style_at(source: &str, position: usize, theme: &Theme<'_>, defaults: bool) -> Style {
    let spans = if defaults {
        let document = tokenize(&mut Go, source, Mode::Combined).unwrap();
        compose(&document, theme).unwrap()
    } else {
        let document = tokenize(&mut WithoutDefaults, source, Mode::Combined).unwrap();
        compose(&document, theme).unwrap()
    };
    spans
        .into_iter()
        .find(|span| span.range.contains(&position))
        .unwrap()
        .style
}

#[test]
fn readonly_references_use_the_language_owned_constant_style() {
    let source = include_str!("../inputs/representative.go");
    let position = source.find("callback(First)").unwrap() + "callback(".len();
    let theme = Theme {
        document_style: palette::style("base").into(),
        styles: [
            ("variable", palette::style("variable").into()),
            ("constant", palette::style("constant").into()),
        ]
        .into_iter()
        .collect(),
        ..Theme::default()
    };
    assert_eq!(
        style_at(source, position, &theme, false),
        palette::style("variable")
    );
    assert_eq!(
        style_at(source, position, &theme, true),
        palette::style("constant")
    );
}

#[test]
fn format_subranges_gain_the_language_style_and_keep_explicit_overrides() {
    let source = include_str!("../inputs/formats.go");
    let position = source.find("%d").unwrap();
    let mut theme = Theme {
        document_style: palette::style("base").into(),
        styles: [
            ("string", palette::style("string").into()),
            ("string.special", palette::style("string.special").into()),
        ]
        .into_iter()
        .collect(),
        ..Theme::default()
    };
    assert_eq!(
        style_at(source, position, &theme, false),
        palette::style("string")
    );
    assert_eq!(
        style_at(source, position, &theme, true),
        palette::style("string.special")
    );
    theme.semantic_rules.push((
        Selector::parse("string.format:go").unwrap(),
        palette::style("semantic.method").into(),
    ));
    assert_eq!(
        style_at(source, position, &theme, true),
        palette::style("semantic.method")
    );
}

#[test]
fn the_complete_projection_keeps_numeric_modifier_styles_past_the_old_limit() {
    let source = include_str!("../inputs/function-substitution-64.go");
    let document = tokenize(&mut Go, source, Mode::Combined).unwrap();
    let mut theme = Theme {
        document_style: palette::style("base").into(),
        styles: [("variable", palette::style("variable").into())]
            .into_iter()
            .collect(),
        ..Theme::default()
    };
    let plain = compose(&document, &theme).unwrap();
    theme.semantic_rules.push((
        Selector::parse("variable.number:go").unwrap(),
        palette::style("number").into(),
    ));
    let styled = compose(&document, &theme).unwrap();
    let mut witnessed = 0;
    for token in document.semantic_tokens() {
        let range = token.range.start as usize..token.range.end as usize;
        if !matches!(&source[range.clone()], "step64" | "leaf") {
            continue;
        }
        let plain = plain
            .iter()
            .find(|span| span.range.contains(&range.start))
            .unwrap();
        let styled = styled
            .iter()
            .find(|span| span.range.contains(&range.start))
            .unwrap();
        assert_eq!(plain.style, palette::style("variable"));
        assert_eq!(styled.style, palette::style("number"));
        witnessed += 1;
    }
    assert_eq!(witnessed, 4);
}

#[test]
fn pointer_contexts_style_the_twelve_witnessed_names() {
    let source = include_str!("../inputs/pointer-contexts.go");
    let document = tokenize(&mut Go, source, Mode::Combined).unwrap();
    let theme = Theme {
        document_style: palette::style("base").into(),
        styles: [("variable", palette::style("variable").into())]
            .into_iter()
            .collect(),
        semantic_rules: vec![
            (
                Selector::parse("variable.pointer:go").unwrap(),
                palette::style("type").into(),
            ),
            (
                Selector::parse("variable.struct:go").unwrap(),
                palette::style("property").into(),
            ),
            (
                Selector::parse("variable.number:go").unwrap(),
                palette::style("number").into(),
            ),
        ],
        ..Theme::default()
    };
    let styles = |spans: Vec<lumink_core::StyledSpan>| {
        spans
            .into_iter()
            .flat_map(|span| std::iter::repeat_n(span.style, span.range.len()))
            .collect::<Vec<_>>()
    };
    let after = styles(compose(&document, &theme).unwrap());
    for (range, new_style) in [
        (161..166, "number"),
        (174..185, "property"),
        (198..207, "type"),
        (255..263, "property"),
        (370..379, "number"),
        (406..417, "property"),
        (419..428, "type"),
        (439..447, "property"),
        (456..461, "number"),
        (487..496, "number"),
        (539..544, "number"),
        (568..573, "number"),
    ] {
        assert!(
            after[range]
                .iter()
                .all(|style| *style == palette::style(new_style))
        );
    }
}
