use lumink_core::{Selector, Theme};

pub use lumink_test_support::palette;

pub fn theme(semantic: bool) -> Theme<'static> {
    let mut theme = Theme {
        document_style: palette::style("base").into(),
        styles: palette::SYNTAX_KEYS
            .iter()
            .map(|&name| (name, palette::style(name).into()))
            .collect(),
        ..Theme::default()
    };
    if semantic {
        // Distinct diagnostic styles for every protocol type. These explicit
        // test rules exercise overlay composition without inventing defaults
        // for Tombi's custom token types in production.
        theme.semantic_rules = [
            ("string", "string"),
            ("number", "number"),
            ("operator", "operator"),
            ("comment", "comment"),
            ("keyword", "keyword"),
            ("table", "namespace"),
            ("key", "property"),
            ("boolean", "boolean"),
            ("offsetDateTime", "string.special"),
            ("localDateTime", "type.builtin"),
            ("localDate", "constant.builtin"),
            ("localTime", "variable.special"),
        ]
        .into_iter()
        .map(|(kind, style)| (Selector::parse(kind).unwrap(), palette::style(style).into()))
        .collect();
    }
    theme
}
