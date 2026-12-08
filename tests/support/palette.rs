//! Diagnostic colors shared by styling tests. Every named style has a distinct color.

use lumink_core::Style;

// Keep the palette independent of the implementation's vocabulary and expected output.
pub const SYNTAX_KEYS: &[&str] = &[
    "comment",
    "string",
    "string.regex",
    "string.escape",
    "number",
    "boolean",
    "constant.builtin",
    "type.builtin",
    "variable.special",
    "keyword",
    "keyword.declaration",
    "keyword.import",
    "keyword.control",
    "keyword.operator.regex",
    "operator",
    "punctuation.bracket",
    "punctuation.delimiter",
    "punctuation.special",
    "function",
    "function.method",
    "constructor",
    "namespace",
    "module",
    "type",
    "type.class",
    "class",
    "type.enum",
    "enum",
    "type.interface",
    "interface",
    "type.parameter",
    "variable.parameter",
    "variable",
    "property",
    "type.enum.member",
    "variant",
    "label",
    "function.builtin",
    "type.class.definition",
    "constant",
    "string.special",
    "parameter",
    "float",
    "type.struct",
    "struct",
    "type.struct.definition",
    "type.definition",
    "function.macro",
    "comment.documentation",
    "comment.doc",
    "function.decorator",
    "function.annotation",
    "attribute",
    "type.enum.definition",
    "type.interface.definition",
    "type.parameter.definition",
];

pub fn style(name: &str) -> Style {
    let index = match name {
        "base" => 0,
        "semantic.method" => SYNTAX_KEYS.len() + 1,
        _ => {
            SYNTAX_KEYS
                .iter()
                .position(|key| *key == name)
                .expect("unknown test style")
                + 1
        }
    };
    Style {
        foreground: Some([u8::try_from(index).unwrap(), 0, 0, 255]),
        ..Style::default()
    }
}

#[cfg(test)]
mod tests {
    use super::{SYNTAX_KEYS, style};
    use std::collections::HashSet;

    #[test]
    fn diagnostic_foregrounds_distinguish_every_style() {
        let names = SYNTAX_KEYS
            .iter()
            .copied()
            .chain(["base", "semantic.method"]);
        let mut colors = HashSet::new();
        for name in names {
            let color = style(name).foreground.expect("diagnostic foreground");
            assert!(
                colors.insert(color),
                "duplicate diagnostic color for {name}"
            );
        }
    }
}
