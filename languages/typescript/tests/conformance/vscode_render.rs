use lumink_core::{
    Mode, PositionEncoding, Style, SyntaxMode, Theme, encode_semantic_tokens, render_ansi,
    render_html, tokenize, tokenize_with_syntax,
};
use lumink_language_typescript::TypeScript;
use lumink_theme_compiler::ThemeSource;

const SOURCE: &str = include_str!("../inputs/syntax/contexts.ts");

#[test]
fn a_compiled_vscode_theme_selects_native_syntax_and_styles_the_whole_document() {
    let bytes = ThemeSource::from_json(include_bytes!("../inputs/themes/context-theme.json"))
        .unwrap()
        .compile()
        .unwrap();
    let theme = Theme::from_bytes(&bytes).unwrap();
    assert_eq!(theme.syntax_mode(), SyntaxMode::Vscode);
    let mut language = TypeScript::without_builtins();
    let vscode =
        tokenize_with_syntax(&mut language, SOURCE, Mode::Combined, theme.syntax_mode()).unwrap();
    let zed = tokenize(&mut language, SOURCE, Mode::Combined).unwrap();
    assert_eq!(vscode.semantic_tokens(), zed.semantic_tokens());
    assert_eq!(
        encode_semantic_tokens(&vscode, PositionEncoding::Utf16),
        encode_semantic_tokens(&zed, PositionEncoding::Utf16)
    );

    let prepared = theme.prepare(vscode.metadata());
    assert!(prepared.compose_document(&zed).is_err());
    let styled = prepared.compose_document(&vscode).unwrap();
    let expected = include_str!("expectations/context-theme.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'));
    let mut spans = styled.spans().iter();
    let mut end = 0;
    for row in expected {
        let mut fields = row.split('\t');
        let start: usize = fields.next().unwrap().parse().unwrap();
        assert_eq!(start, end, "reference must cover the entire document");
        end = fields.next().unwrap().parse().unwrap();
        let color = fields.next().unwrap().strip_prefix('#').unwrap();
        let rgb = u32::from_str_radix(color, 16).unwrap().to_be_bytes();
        let style = Style {
            foreground: Some([rgb[1], rgb[2], rgb[3], 255]),
            underline: (fields.next() == Some("true")).then_some(true),
            ..Style::default()
        };
        let span = spans.next().expect("missing output span");
        assert_eq!(span.range, start..end);
        assert_eq!(
            span.style,
            style,
            "bytes {start}..{end}: {:?}",
            &SOURCE[start..end]
        );
    }
    assert!(spans.next().is_none());
    assert_eq!(end, SOURCE.len());
    assert!(render_html(&styled).contains("text-decoration-line:underline;"));
    assert!(render_ansi(&styled).contains("38;2;96;112;128m"));
}
