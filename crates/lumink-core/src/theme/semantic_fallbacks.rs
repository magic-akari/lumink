pub(super) struct FallbackRule {
    pub modifiers: &'static [&'static str],
    pub styles: &'static [&'static str],
}

/// Witnessed Zed defaults, ordered from general to modifier-specific rules.
/// Each rule uses the first exact style key available in the theme.
pub(super) fn rules(kind: &str) -> &'static [FallbackRule] {
    match kind {
        "namespace" => &[FallbackRule {
            modifiers: &[],
            styles: &["namespace", "module", "type"],
        }],
        "class" => &[
            FallbackRule {
                modifiers: &[],
                styles: &["type.class", "class", "type"],
            },
            FallbackRule {
                modifiers: &["declaration"],
                styles: &["type.class.definition", "type.definition"],
            },
        ],
        "enum" => &[
            FallbackRule {
                modifiers: &[],
                styles: &["type.enum", "enum", "type"],
            },
            FallbackRule {
                modifiers: &["declaration"],
                styles: &["type.enum.definition", "type.definition"],
            },
        ],
        "interface" => &[
            FallbackRule {
                modifiers: &[],
                styles: &["type.interface", "interface", "type"],
            },
            FallbackRule {
                modifiers: &["declaration"],
                styles: &["type.interface.definition", "type.definition"],
            },
        ],
        "struct" => &[
            FallbackRule {
                modifiers: &[],
                styles: &["type.struct", "struct", "type"],
            },
            FallbackRule {
                modifiers: &["declaration"],
                styles: &["type.struct.definition", "type.definition"],
            },
        ],
        "typeParameter" => &[
            FallbackRule {
                modifiers: &[],
                styles: &["type.parameter", "type"],
            },
            FallbackRule {
                modifiers: &["declaration"],
                styles: &["type.parameter.definition", "type.definition"],
            },
        ],
        "type" => &[FallbackRule {
            modifiers: &[],
            styles: &["type"],
        }],
        "parameter" => &[FallbackRule {
            modifiers: &[],
            styles: &["variable.parameter"],
        }],
        "variable" => &[FallbackRule {
            modifiers: &[],
            styles: &["variable"],
        }],
        "property" => &[FallbackRule {
            modifiers: &[],
            styles: &["property"],
        }],
        "enumMember" => &[FallbackRule {
            modifiers: &[],
            styles: &["type.enum.member", "type.enum", "variant"],
        }],
        "function" => &[
            FallbackRule {
                modifiers: &[],
                styles: &["function"],
            },
            FallbackRule {
                modifiers: &["defaultLibrary"],
                styles: &["function.builtin"],
            },
        ],
        "method" => &[
            FallbackRule {
                modifiers: &[],
                styles: &["function.method", "function"],
            },
            FallbackRule {
                modifiers: &["defaultLibrary"],
                styles: &["function.builtin"],
            },
        ],
        "label" => &[FallbackRule {
            modifiers: &[],
            styles: &["label"],
        }],
        "macro" => &[FallbackRule {
            modifiers: &[],
            styles: &["function.macro", "function"],
        }],
        "decorator" => &[FallbackRule {
            modifiers: &[],
            styles: &["function.decorator", "function.annotation", "attribute"],
        }],
        "comment" => &[
            FallbackRule {
                modifiers: &[],
                styles: &["comment"],
            },
            FallbackRule {
                modifiers: &["documentation"],
                styles: &["comment.documentation", "comment.doc"],
            },
        ],
        "string" => &[FallbackRule {
            modifiers: &[],
            styles: &["string"],
        }],
        "keyword" => &[FallbackRule {
            modifiers: &[],
            styles: &["keyword"],
        }],
        "number" => &[FallbackRule {
            modifiers: &[],
            styles: &["number"],
        }],
        "operator" => &[FallbackRule {
            modifiers: &[],
            styles: &["operator"],
        }],
        _ => &[],
    }
}
