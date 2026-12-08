use lumink_core::{
    ColorPatch, Language, Mode, Selector, Style, StylePatch, SyntaxMode, Theme, VscodeSelector,
    render_ansi, render_html, tokenize_with_syntax,
};
use lumink_language_toml::Toml;

const SOURCE: &str = "plain = 1\n[table]\nvalue = { inner = 2, nested = [{ inner = 3 }] }\n";

fn theme(semantic: bool) -> Theme<'static> {
    let mut theme = Theme {
        document_style: StylePatch {
            foreground: ColorPatch::Set([10, 20, 30, 255]),
            background: ColorPatch::Set([40, 50, 60, 255]),
            bold: Some(false),
            italic: Some(false),
            underline: Some(false),
            strikethrough: Some(false),
        },
        vscode_syntax: Some(
            [
                (
                    "support.type.property-name.toml",
                    StylePatch {
                        foreground: ColorPatch::Set([70, 80, 90, 255]),
                        bold: Some(true),
                        ..StylePatch::default()
                    },
                ),
                (
                    "meta.table.inline.toml support.type.property-name.toml",
                    StylePatch {
                        foreground: ColorPatch::Set([100, 110, 120, 255]),
                        italic: Some(true),
                        ..StylePatch::default()
                    },
                ),
                (
                    "meta.array.toml meta.table.inline.toml support.type.property-name.toml",
                    StylePatch {
                        foreground: ColorPatch::Set([130, 140, 150, 255]),
                        background: ColorPatch::Set([160, 170, 180, 255]),
                        bold: Some(true),
                        italic: Some(true),
                        underline: Some(true),
                        strikethrough: Some(false),
                    },
                ),
            ]
            .into_iter()
            .map(|(selector, style)| (VscodeSelector::parse(selector).unwrap(), style))
            .collect(),
        ),
        ..Theme::default()
    };
    if semantic {
        theme.semantic_rules.push((
            Selector::parse("key:toml").unwrap(),
            StylePatch {
                foreground: ColorPatch::Document,
                background: ColorPatch::Set([190, 200, 210, 255]),
                bold: Some(false),
                italic: Some(false),
                underline: Some(false),
                strikethrough: Some(true),
            },
        ));
    }
    theme
}

#[test]
fn parent_scopes_select_distinct_styles_for_the_same_key_leaf() {
    let document =
        tokenize_with_syntax(&mut Toml, SOURCE, Mode::Combined, SyntaxMode::Vscode).unwrap();
    let theme = theme(false);
    let encoded = theme.encode().unwrap();
    let decoded = Theme::from_bytes(&encoded).unwrap();
    let styled = decoded
        .prepare(Toml.metadata())
        .compose_document(&document)
        .unwrap();
    let mut bytes = vec![Style::default(); SOURCE.len()];
    for span in styled.spans() {
        bytes[span.range.clone()].fill(span.style);
    }
    let base = Style {
        foreground: Some([10, 20, 30, 255]),
        background: Some([40, 50, 60, 255]),
        bold: Some(false),
        italic: Some(false),
        underline: Some(false),
        strikethrough: Some(false),
    };
    let root = Style {
        foreground: Some([70, 80, 90, 255]),
        bold: Some(true),
        ..base
    };
    let inline = Style {
        foreground: Some([100, 110, 120, 255]),
        italic: Some(true),
        ..root
    };
    let nested = Style {
        foreground: Some([130, 140, 150, 255]),
        background: Some([160, 170, 180, 255]),
        underline: Some(true),
        ..inline
    };
    let mut expected = vec![base; SOURCE.len()];
    for (marker, key, style) in [
        ("plain", "plain", root),
        ("value", "value", root),
        ("inner = 2", "inner", inline),
        ("nested", "nested", inline),
        ("inner = 3", "inner", nested),
    ] {
        let offset = SOURCE.find(marker).unwrap();
        expected[offset..offset + key.len()].fill(style);
    }
    assert_eq!(bytes, expected);
    assert!(render_html(&styled).contains(
        "<span style=\"color:#828c96;background-color:#a0aab4;font-weight:bold;font-style:italic;text-decoration-line:underline;\">inner</span>"
    ));
    assert!(
        render_ansi(&styled).contains("\x1b[38;2;130;140;150;48;2;160;170;180;1;3;4minner\x1b[")
    );
    assert_eq!(
        styled
            .spans()
            .iter()
            .map(|span| &SOURCE[span.range.clone()])
            .collect::<String>(),
        SOURCE
    );
}

#[test]
fn semantic_patches_overlay_all_six_fields_and_restore_document_colors() {
    let document =
        tokenize_with_syntax(&mut Toml, SOURCE, Mode::Combined, SyntaxMode::Vscode).unwrap();
    let theme = theme(true);
    let styled = theme
        .prepare(Toml.metadata())
        .compose_document(&document)
        .unwrap();
    let mut bytes = vec![Style::default(); SOURCE.len()];
    for span in styled.spans() {
        bytes[span.range.clone()].fill(span.style);
    }
    let expected = Style {
        foreground: Some([10, 20, 30, 255]),
        background: Some([190, 200, 210, 255]),
        bold: Some(false),
        italic: Some(false),
        underline: Some(false),
        strikethrough: Some(true),
    };
    for token in document
        .semantic_tokens()
        .iter()
        .filter(|token| Toml.metadata().legend.token_types[token.kind.0 as usize] == "key")
    {
        assert!(
            bytes[token.range.start as usize..token.range.end as usize]
                .iter()
                .all(|style| *style == expected)
        );
    }
    assert!(render_html(&styled).contains(
        "<span style=\"background-color:#bec8d2;text-decoration-line:line-through;\">plain</span>"
    ));
    assert!(
        render_ansi(&styled)
            .starts_with("\x1b[38;2;10;20;30;48;2;190;200;210;9mplain\x1b[48;2;40;50;60;29m")
    );
}
