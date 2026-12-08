use std::{collections::BTreeMap, fs, path::Path};

use lumink_core::SyntaxMode;
use lumink_theme_compiler::ThemeSource;
use serde_json::{Map, Value, json};

const ZED: &str = include_str!("inputs/themes/zed-syntax.json");
const VSCODE: &str = include_str!("inputs/themes/vscode-semantic.json");
const PROJECTIONS: &str = include_str!("inputs/themes/semantic-projections.json");
const FLAGS: [&str; 4] = ["bold", "italic", "underline", "strikethrough"];

fn sources() -> BTreeMap<String, ThemeSource> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/lumink-themes/src");
    let mut sources = BTreeMap::new();
    for family in fs::read_dir(root).unwrap() {
        let path = family.unwrap().path();
        if !path.is_dir() {
            continue;
        }
        for entry in fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "json") {
                let id = path.file_stem().unwrap().to_str().unwrap().to_owned();
                let source = ThemeSource::from_json(&fs::read(&path).unwrap()).unwrap();
                assert!(sources.insert(id, source).is_none());
            }
        }
    }
    sources
}

fn reference(syntax: Map<String, Value>, semantic: Map<String, Value>) -> ThemeSource {
    let json = json!({
        "name": "Upstream reference", "document": {},
        "syntax": syntax, "semantic": semantic,
    });
    ThemeSource::from_json(&serde_json::to_vec(&json).unwrap()).unwrap()
}

fn zed_style(value: &Value) -> Value {
    let style = value.as_object().unwrap();
    let mut result = Map::new();
    for (field, value) in style {
        if value.is_null() {
            continue;
        }
        match field.as_str() {
            "color" | "background_color" => {
                // The fixed GitHub Classic source spells two absent colors "null".
                if value == "null" {
                    continue;
                }
                let target = if field == "color" {
                    "foreground"
                } else {
                    "background"
                };
                result.insert(target.into(), value.clone());
            }
            "font_style" => {
                assert!(matches!(value.as_str(), Some("italic" | "normal")));
                result.insert("italic".into(), (value == "italic").into());
            }
            "font_weight" => {
                result.insert("bold".into(), (value.as_u64().unwrap() >= 700).into());
            }
            _ => panic!("unmapped Zed style field {field}"),
        }
    }
    Value::Object(result)
}

fn semantic_style(value: &Value) -> Value {
    if value.is_string() {
        return value.clone();
    }
    let mut result = value.as_object().unwrap().clone();
    if let Some(font_style) = result.remove("fontStyle") {
        let words: Vec<_> = font_style.as_str().unwrap().split_whitespace().collect();
        for flag in FLAGS {
            result.insert(flag.into(), words.contains(&flag).into());
        }
    }
    Value::Object(result)
}

#[test]
fn syntax_matches_zed_with_the_reviewed_github_classic_corrections() {
    let upstream: BTreeMap<String, Value> = serde_json::from_str(ZED).unwrap();
    let sources = sources();
    assert!(sources.keys().eq(upstream.keys()));
    for (id, source) in sources {
        assert_eq!(source.syntax_mode, SyntaxMode::Zed, "{id}");
        let original = upstream[&id]["style"]["syntax"].as_object().unwrap();
        let mut syntax: Map<_, _> = original
            .iter()
            .map(|(key, style)| (key.clone(), zed_style(style)))
            .collect();
        // The two GitHub Classic variants correct a literal "null" upstream color.
        let correction = match id.as_str() {
            "github-dark" => Some("#f97583"),
            "github-light" => Some("#d73a49"),
            _ => None,
        };
        if let Some(color) = correction {
            assert_eq!(original["keyword.type"]["color"], "null");
            syntax.insert("keyword.type".into(), color.into());
        }
        let expected = reference(syntax, Map::new());
        let actual: BTreeMap<_, _> = source.styles.into_iter().collect();
        assert_eq!(actual, expected.styles.into_iter().collect(), "{id}");
    }
}

#[test]
fn semantic_matches_vscode_values_and_rule_order() {
    let upstream: BTreeMap<String, Value> = serde_json::from_str(VSCODE).unwrap();
    let projections: BTreeMap<String, Value> = serde_json::from_str(PROJECTIONS).unwrap();
    let sources = sources();
    assert!(sources.keys().eq(upstream.keys()));
    for (id, source) in sources {
        assert!(
            upstream[&id]["rules"].is_null() || upstream[&id]["source"]["url"].is_string(),
            "{id}: expected a pinned source for the rules"
        );
        if projections.contains_key(&id) {
            assert!(
                upstream[&id]["rules"].is_null(),
                "{id}: direct rules take precedence"
            );
            continue;
        }
        let semantic = if upstream[&id]["rules"].is_null() {
            // A reviewed null reference must not acquire invented semantic rules.
            Map::new()
        } else {
            upstream[&id]["rules"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(key, style)| (key.clone(), semantic_style(style)))
                .collect()
        };
        let expected = reference(Map::new(), semantic);
        assert_eq!(source.semantic_rules, expected.semantic_rules, "{id}");
    }
}

#[test]
fn derived_semantics_preserve_vscode_selectors_and_named_palette_roles() {
    let upstream: BTreeMap<String, Value> = serde_json::from_str(VSCODE).unwrap();
    let projections: BTreeMap<String, Value> = serde_json::from_str(PROJECTIONS).unwrap();
    let sources = sources();
    for (id, projection) in projections {
        assert!(
            upstream[&id]["rules"].is_null(),
            "{id}: direct rules take precedence"
        );
        let colors: BTreeMap<_, _> = projection["palette"]["roles"]
            .as_object()
            .unwrap()
            .values()
            .map(|role| (role["from"].as_str().unwrap(), role["to"].as_str().unwrap()))
            .collect();
        let base = projection["from"].as_str().unwrap();
        let semantic = upstream[base]["rules"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(selector, style)| {
                let mut style = style.clone();
                match &mut style {
                    Value::String(color) => *color = colors[color.as_str()].to_owned(),
                    Value::Object(fields) => {
                        for field in ["foreground", "background"] {
                            if let Some(Value::String(color)) = fields.get_mut(field) {
                                *color = colors[color.as_str()].to_owned();
                            }
                        }
                    }
                    _ => panic!("{id}: invalid semantic style"),
                }
                (selector.clone(), semantic_style(&style))
            })
            .collect();
        let expected = reference(Map::new(), semantic);
        assert_eq!(sources[&id].semantic_rules, expected.semantic_rules, "{id}");
    }
}
