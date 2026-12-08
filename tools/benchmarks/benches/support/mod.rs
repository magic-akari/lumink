use std::fmt::Write;

use lumink_core::{Language, Mode, Selector, Style, Theme, TokenizedDocument, tokenize};
use lumink_language_typescript::TypeScript;

#[derive(Clone, Copy)]
pub enum Case {
    Syntax,
    Semantic,
    Declarations(usize),
    Aliases(usize),
    Narrowed(usize),
    Mapped(usize),
}

impl Case {
    pub fn source(self) -> &'static str {
        let source = match self {
            Self::Syntax => {
                return include_str!(
                    "../../../../languages/typescript/tests/inputs/roles/agreement.ts"
                );
            }
            Self::Semantic => {
                return include_str!(
                    "../../../../languages/typescript/tests/inputs/semantic/highlight-evidence.ts"
                );
            }
            Self::Declarations(count) => declarations(count),
            Self::Aliases(count) => aliases(count),
            Self::Narrowed(count) => narrowed(count),
            Self::Mapped(count) => mapped(count),
        };
        // Each benchmark runs in its own process. Input generation and its
        // destruction stay outside the measured function.
        Box::leak(source.into_boxed_str())
    }
}

fn declarations(count: usize) -> String {
    let mut source = String::new();
    for index in 0..count {
        writeln!(
            source,
            "namespace N{index} {{
    interface Callable {{ (value: number): string }}
    interface Handler extends Callable {{ readonly label: string; run(): void }}
    declare const handler: Handler;
    handler(42);
    handler.label;
    handler.run();
}}"
        )
        .unwrap();
    }
    source
}

fn aliases(count: usize) -> String {
    let mut source = String::from("const callback0 = () => 42;\n");
    for index in 1..=count {
        writeln!(source, "const callback{index} = callback{};", index - 1).unwrap();
    }
    writeln!(source, "callback{count}();").unwrap();
    source
}

fn narrowed(count: usize) -> String {
    let mut source = String::from("type Input = ");
    for index in 0..count {
        if index > 0 {
            source.push('|');
        }
        write!(
            source,
            "{{ readonly tag: \"k{index}\"; payload: {{ run(): void }} }}"
        )
        .unwrap();
    }
    source.push_str("; declare const input: Input; if (input.tag === \"k0\") {\n");
    for index in 0..count {
        writeln!(
            source,
            "const value{index} = input.payload; value{index}.run();"
        )
        .unwrap();
    }
    source.push('}');
    source
}

fn mapped(count: usize) -> String {
    let mut source = String::from("type Key = ");
    for index in 0..count {
        if index > 0 {
            source.push('|');
        }
        write!(source, "\"k{index}\"").unwrap();
    }
    source.push_str(
        "; type Fields = { [K in Key]: { run(): void } }; declare const fields: Fields;\n",
    );
    for index in 0..count {
        writeln!(source, "fields.k{index}.run();").unwrap();
    }
    source
}

pub struct HighlightInput {
    pub source: &'static str,
    pub theme: Theme<'static>,
}

pub fn highlight_input(case: Case) -> &'static HighlightInput {
    Box::leak(Box::new(HighlightInput {
        source: case.source(),
        theme: theme(),
    }))
}

pub struct CompositionInput {
    pub document: TokenizedDocument<'static>,
    pub theme: Theme<'static>,
}

pub fn composition_input(case: Case) -> &'static CompositionInput {
    Box::leak(Box::new(CompositionInput {
        document: tokenize(&mut TypeScript::default(), case.source(), Mode::Combined).unwrap(),
        theme: theme(),
    }))
}

fn theme() -> Theme<'static> {
    let mut syntax = TypeScript::default()
        .metadata()
        .capture_names
        .iter()
        .enumerate()
        .map(|(index, &name)| {
            (
                name,
                Style {
                    foreground: Some([u8::try_from(index + 1).unwrap(), 128, 192, 255]),
                    ..Style::default()
                },
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    // Include semantic fallback keys that are absent from the syntax vocabulary.
    for (index, name) in [
        "type",
        "namespace",
        "variable",
        "variable.parameter",
        "property",
    ]
    .into_iter()
    .enumerate()
    {
        syntax.insert(
            name,
            Style {
                foreground: Some([128, u8::try_from(index + 1).unwrap(), 192, 255]),
                ..Style::default()
            },
        );
    }
    Theme {
        document_style: Style {
            foreground: Some([220, 220, 220, 255]),
            background: Some([24, 24, 24, 255]),
            ..Style::default()
        }
        .into(),
        styles: syntax
            .into_iter()
            .map(|(name, style)| (name, style.into()))
            .collect(),
        semantic_rules: vec![
            (
                Selector::parse("*.declaration:typescript").unwrap(),
                Style {
                    bold: Some(true),
                    ..Style::default()
                }
                .into(),
            ),
            (
                Selector::parse("*.readonly").unwrap(),
                Style {
                    italic: Some(true),
                    ..Style::default()
                }
                .into(),
            ),
        ],
        ..Theme::default()
    }
}
