//! Complete advertised Pyrefly responses through the public pipeline.

use super::fixtures::{self, Case, Upstream};
use lumink_core::{
    Mode, PositionEncoding, SyntaxMode, encode_semantic_tokens, tokenize, tokenize_semantic,
    tokenize_with_syntax,
};
use lumink_language_python::Python;
use serde_json::{Value, json};

fn utf16_positions(source: &str) -> Vec<Vec<Option<usize>>> {
    let mut lines = Vec::new();
    let mut line = vec![Some(0)];
    let mut chars = source.char_indices().peekable();
    while let Some((offset, ch)) = chars.next() {
        if matches!(ch, '\r' | '\n') {
            let crlf = ch == '\r' && chars.next_if(|(_, next)| *next == '\n').is_some();
            lines.push(line);
            line = vec![Some(offset + 1 + usize::from(crlf))];
            continue;
        }
        if ch.len_utf16() == 2 {
            line.push(None);
        }
        line.push(Some(offset + ch.len_utf8()));
    }
    lines.push(line);
    lines
}

fn compare(case: Case) {
    let name = &case.name;
    let source = &case.source;
    let mut snapshot: Value = serde_json::from_str(&case.snapshot).unwrap();
    assert_eq!(
        snapshot["sourceSha256"],
        fixtures::source_hash(source),
        "{name}"
    );
    assert_eq!(snapshot["positionEncoding"], "utf-16", "{name}");
    let expected: Vec<[u32; 5]> =
        serde_json::from_value(snapshot["profiles"]["advertised-no-overlap"].take()).unwrap();

    let document = tokenize(&mut Python, source, Mode::Combined).unwrap();
    let semantic = tokenize_semantic(&mut Python, source).unwrap();
    let vscode =
        tokenize_with_syntax(&mut Python, source, Mode::Combined, SyntaxMode::Vscode).unwrap();
    let tokens = semantic.semantic_tokens();
    assert_eq!(tokens, document.semantic_tokens(), "{name}");
    assert_eq!(tokens, vscode.semantic_tokens(), "{name}");
    let legend = &document.metadata().legend;
    assert_eq!(
        json!(legend.token_types),
        snapshot["legend"]["tokenTypes"],
        "{name}"
    );
    assert_eq!(
        json!(legend.token_modifiers),
        snapshot["legend"]["tokenModifiers"],
        "{name}"
    );

    let positions = utf16_positions(source);
    let mut line = 0;
    let mut column = 0;
    assert_eq!(tokens.len(), expected.len(), "{name}: semantic token count");
    for (index, (token, &[delta_line, delta_column, length, kind, modifiers])) in
        tokens.iter().zip(&expected).enumerate()
    {
        line += delta_line as usize;
        column = if delta_line == 0 { column } else { 0 } + delta_column as usize;
        let start = positions[line][column].expect("start splits a surrogate pair");
        let end = positions[line][column + length as usize].expect("end splits a surrogate pair");
        assert_eq!(
            token.range.start as usize..token.range.end as usize,
            start..end,
            "{name}: token {index}"
        );
        assert_eq!(
            (token.kind.0, token.modifiers),
            (kind, modifiers),
            "{name}: token {index} at {start}..{end}"
        );
    }
    assert_eq!(
        encode_semantic_tokens(&semantic, PositionEncoding::Utf16).unwrap(),
        expected.as_flattened(),
        "{name}: complete UTF-16 response"
    );
}

#[test]
fn advertised_pyrefly_tokens_match_for_every_semantic_input() {
    for case in fixtures::cases(Upstream::Pyrefly) {
        compare(case);
    }
}
