use lumink_core::{Mode, PositionEncoding, encode_semantic_tokens, tokenize, tokenize_semantic};
use lumink_language_typescript::TypeScript;

#[test]
fn matches_full_typescript_go_wire_response() {
    // The client advertises the adapter's legend and uses UTF-16 with CRLF.
    let source = "export function 名称(值: string) {\r\n  const 副本 = 值;\r\n  return \"😀\" + 副本;\r\n}\r\n名称(\"好\");\r\n";
    let combined = tokenize(&mut TypeScript::without_builtins(), source, Mode::Combined).unwrap();
    let doc = tokenize_semantic(&mut TypeScript::without_builtins(), source).unwrap();
    assert_eq!(doc.semantic_tokens(), combined.semantic_tokens());
    let legend = &doc.metadata().legend;
    assert_eq!(
        legend.token_types,
        [
            "namespace",
            "class",
            "enum",
            "interface",
            "typeParameter",
            "type",
            "parameter",
            "variable",
            "property",
            "enumMember",
            "function",
            "method"
        ]
    );
    assert_eq!(
        legend.token_modifiers,
        [
            "declaration",
            "readonly",
            "static",
            "async",
            "defaultLibrary",
            "local"
        ]
    );
    assert_eq!(
        encode_semantic_tokens(&doc, PositionEncoding::Utf16).unwrap(),
        [
            0, 16, 2, 10, 1, 0, 3, 1, 6, 1, 1, 8, 2, 7, 35, 0, 5, 1, 6, 0, 1, 16, 2, 7, 34, 2, 0,
            2, 10, 0
        ]
    );
}
