//! Project concrete token roles without resolving a schema or binding names.

use apollo_parser::{SyntaxKind, SyntaxNode, SyntaxToken};
use lumink_core::{Capture, CaptureId};

#[repr(u32)]
#[derive(Clone, Copy)]
enum Kind {
    Comment,
    String,
    Number,
    Float,
    Boolean,
    BuiltinConstant,
    Keyword,
    Operator,
    Bracket,
    Delimiter,
    Special,
    Type,
    BuiltinType,
    Property,
    Variable,
    Parameter,
}

pub(super) const CAPTURE_NAMES: &[&str] = &[
    "comment",
    "string",
    "number",
    "float",
    "boolean",
    "constant.builtin",
    "keyword",
    "operator",
    "punctuation.bracket",
    "punctuation.delimiter",
    "punctuation.special",
    "type",
    "type.builtin",
    "property",
    "variable",
    "parameter",
];

pub(super) fn collect(root: &SyntaxNode) -> Vec<Capture> {
    let mut captures = Vec::new();
    for element in root.descendants_with_tokens() {
        let Some(token) = element.into_token() else {
            continue;
        };
        let Some(kind) = classify(&token) else {
            continue;
        };
        let range = token.text_range();
        if !range.is_empty() {
            captures.push(Capture {
                range: u32::from(range.start())..u32::from(range.end()),
                kind: CaptureId(kind as u32),
            });
        }
    }
    captures
}

fn classify(token: &SyntaxToken) -> Option<Kind> {
    let parent = token.parent()?;
    if parent.kind() == SyntaxKind::NAME {
        return classify_name(&parent);
    }
    if parent.kind() == SyntaxKind::DIRECTIVE_LOCATION {
        return Some(Kind::BuiltinType);
    }
    match token.kind() {
        SyntaxKind::COMMENT => Some(Kind::Comment),
        SyntaxKind::STRING => Some(if parent.parent()?.kind() == SyntaxKind::DESCRIPTION {
            Kind::Comment
        } else {
            Kind::String
        }),
        SyntaxKind::INT => Some(Kind::Number),
        SyntaxKind::FLOAT => Some(Kind::Float),
        SyntaxKind::true_KW | SyntaxKind::false_KW => Some(Kind::Boolean),
        SyntaxKind::null_KW => Some(Kind::BuiltinConstant),
        SyntaxKind::IDENT => classify_name(&parent),
        SyntaxKind::DOLLAR if parent.kind() == SyntaxKind::VARIABLE => variable_kind(&parent),
        SyntaxKind::AT
            if matches!(
                parent.kind(),
                SyntaxKind::DIRECTIVE | SyntaxKind::DIRECTIVE_DEFINITION
            ) =>
        {
            Some(Kind::Type)
        }
        SyntaxKind::EQ => Some(Kind::Operator),
        SyntaxKind::AMP | SyntaxKind::PIPE | SyntaxKind::COLON => Some(Kind::Delimiter),
        SyntaxKind::BANG | SyntaxKind::SPREAD => Some(Kind::Special),
        SyntaxKind::L_PAREN
        | SyntaxKind::R_PAREN
        | SyntaxKind::L_CURLY
        | SyntaxKind::R_CURLY
        | SyntaxKind::L_BRACK
        | SyntaxKind::R_BRACK => Some(Kind::Bracket),
        kind if kind.is_keyword() => Some(Kind::Keyword),
        _ => None,
    }
}

fn classify_name(name: &SyntaxNode) -> Option<Kind> {
    let context = name.parent()?;
    match context.kind() {
        SyntaxKind::NAMED_TYPE
        | SyntaxKind::SCALAR_TYPE_DEFINITION
        | SyntaxKind::OBJECT_TYPE_DEFINITION
        | SyntaxKind::INTERFACE_TYPE_DEFINITION
        | SyntaxKind::UNION_TYPE_DEFINITION
        | SyntaxKind::ENUM_TYPE_DEFINITION
        | SyntaxKind::INPUT_OBJECT_TYPE_DEFINITION
        | SyntaxKind::SCALAR_TYPE_EXTENSION
        | SyntaxKind::OBJECT_TYPE_EXTENSION
        | SyntaxKind::INTERFACE_TYPE_EXTENSION
        | SyntaxKind::UNION_TYPE_EXTENSION
        | SyntaxKind::ENUM_TYPE_EXTENSION
        | SyntaxKind::INPUT_OBJECT_TYPE_EXTENSION
        | SyntaxKind::DIRECTIVE
        | SyntaxKind::DIRECTIVE_DEFINITION => Some(Kind::Type),
        SyntaxKind::FIELD
        | SyntaxKind::ALIAS
        | SyntaxKind::OBJECT_FIELD
        | SyntaxKind::FIELD_DEFINITION
        | SyntaxKind::ENUM_VALUE => Some(Kind::Property),
        SyntaxKind::ARGUMENT => Some(Kind::Parameter),
        SyntaxKind::INPUT_VALUE_DEFINITION => match context.parent()?.kind() {
            SyntaxKind::ARGUMENTS_DEFINITION => Some(Kind::Parameter),
            SyntaxKind::INPUT_FIELDS_DEFINITION => Some(Kind::Property),
            _ => None,
        },
        SyntaxKind::VARIABLE => variable_kind(&context),
        SyntaxKind::OPERATION_DEFINITION | SyntaxKind::FRAGMENT_NAME => Some(Kind::Variable),
        _ => None,
    }
}

fn variable_kind(variable: &SyntaxNode) -> Option<Kind> {
    match variable.parent()?.kind() {
        SyntaxKind::VARIABLE_DEFINITION => Some(Kind::Parameter),
        _ => Some(Kind::Variable),
    }
}
