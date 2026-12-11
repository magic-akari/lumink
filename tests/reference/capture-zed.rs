use std::{
    env,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use lumink_reference::files::{self, Result};
use serde_json::{Value, json};
use streaming_iterator::StreamingIterator;
use tree_sitter::{Language, Parser, Query, QueryCursor};
use tree_sitter_loader::Loader;

mod markdown;

struct Grammar {
    language: Language,
    query: Query,
    injections: Option<Query>,
    info: Value,
}

fn capture_range_order(left: &Value, right: &Value) -> std::cmp::Ordering {
    left["start"]
        .as_u64()
        .cmp(&right["start"].as_u64())
        .then_with(|| right["end"].as_u64().cmp(&left["end"].as_u64()))
}

fn load(root: &Path, name: &str, manifest: &Value) -> Result<Grammar> {
    let info = &manifest["languages"][name];
    let directory = root.join(name);
    let file_hashes = info["files"]
        .as_object()
        .ok_or("missing source hashes; run prepare-zed.cjs")?;
    let check_query_pin = |kind: &str, expected: &str| -> Result<()> {
        let file = format!("queries/{kind}.scm");
        if file_hashes.get(&file).and_then(Value::as_str) != Some(expected) {
            return Err(format!("pinned {kind} query checksum mismatch: {name}").into());
        }
        Ok(())
    };
    match &info["querySha256"] {
        Value::Null => {}
        Value::String(expected) => check_query_pin("highlights", expected)?,
        Value::Object(pins) => {
            for (kind, expected) in pins {
                check_query_pin(kind, expected.as_str().ok_or("invalid query checksum")?)?;
            }
        }
        _ => return Err("invalid query checksum".into()),
    }
    for (file, hash) in file_hashes {
        if files::sha256(&fs::read(directory.join(file))?)
            != hash.as_str().ok_or("invalid source hash")?
        {
            return Err(format!("pinned source checksum mismatch: {name}/{file}").into());
        }
    }
    let source = directory.join(
        info["src"]
            .as_str()
            .ok_or("missing grammar source directory")?,
    );
    let binary = directory.join(format!("reference.{}", env::consts::DLL_EXTENSION));
    // Compile into the explicit reference cache. The pinned loader's build
    // helper otherwise creates global cache/lock files outside that directory.
    let mut objects = Vec::new();
    for filename in ["parser.c", "scanner.c"] {
        let input = source.join(filename);
        if !input.exists() {
            continue;
        }
        let object = directory.join(format!("{filename}.o"));
        let result = Command::new("cc")
            .args(["-std=c11", "-O2", "-fPIC", "-I"])
            .arg(&source)
            .arg("-c")
            .arg(&input)
            .arg("-o")
            .arg(&object)
            .output()?;
        if !result.status.success() {
            return Err(String::from_utf8_lossy(&result.stderr).into_owned().into());
        }
        objects.push(object);
    }
    let result = Command::new("cc")
        .arg(if cfg!(target_os = "macos") {
            "-dynamiclib"
        } else {
            "-shared"
        })
        .args(&objects)
        .arg("-o")
        .arg(&binary)
        .output()?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr).into_owned().into());
    }
    let language = Loader::load_language(&binary, &format!("tree_sitter_{name}"))?;
    let read_query = |file: &str| -> Result<Query> {
        let source = fs::read_to_string(directory.join(file))?;
        Ok(Query::new(&language, &source)?)
    };
    let query = read_query("queries/highlights.scm")?;
    let injections_path = "queries/injections.scm";
    let injections = file_hashes
        .contains_key(injections_path)
        .then(|| read_query(injections_path))
        .transpose()?;
    Ok(Grammar {
        language,
        query,
        injections,
        info: info.clone(),
    })
}

fn captures(query: &Query, tree: &tree_sitter::Tree, source: &str, offset: usize) -> Vec<Value> {
    let mut cursor = QueryCursor::new();
    let mut stream = cursor.captures(query, tree.root_node(), source.as_bytes());
    let mut output = Vec::new();
    while let Some((matched, index)) = stream.next() {
        let capture = matched.captures()[*index];
        let range = capture.node.byte_range();
        output.push(json!({
            "sequence": output.len(), "start": offset + range.start, "end": offset + range.end,
            "capture": query.capture_names()[capture.index as usize], "capture_id": capture.index,
            "pattern_index": matched.pattern_index, "capture_index_in_match": index,
            "node_kind": capture.node.kind(), "text": &source[range],
        }));
    }
    output
}

fn parse(grammar: &Grammar, source: &str) -> Result<tree_sitter::Tree> {
    let mut parser = Parser::new();
    parser.set_language(&grammar.language)?;
    parser
        .parse(source, None)
        .ok_or_else(|| "reference parser returned no tree".into())
}

fn lua_docs(
    doc: &Grammar,
    query: &Query,
    tree: &tree_sitter::Tree,
    source: &str,
) -> Result<(Vec<Value>, usize, usize)> {
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, tree.root_node(), source.as_bytes());
    let mut captures_out = Vec::new();
    let mut regions = 0;
    let mut errors = 0;
    while let Some(matched) = matches.next() {
        if !query
            .property_settings(matched.pattern_index)
            .iter()
            .any(|setting| {
                setting.key.as_ref() == "injection.language"
                    && setting.value.as_deref() == Some("emmyluadoc")
            })
        {
            continue;
        }
        for capture in matched.captures() {
            if query.capture_names()[capture.index as usize] != "injection.content" {
                continue;
            }
            let range = capture.node.byte_range();
            let fragment = &source[range.clone()];
            let tree = parse(doc, fragment)?;
            regions += 1;
            errors += usize::from(tree.root_node().has_error());
            captures_out.extend(captures(&doc.query, &tree, fragment, range.start));
        }
    }
    Ok((captures_out, regions, errors))
}

fn lua_tsv(rows: &[Value], header: &str) -> Result<String> {
    let mut text = String::from(header);
    text.push_str(
        "# Raw captures in query cursor order: UTF-8 byte start, end, capture, pattern index.\n",
    );
    for row in rows {
        writeln!(
            text,
            "{}\t{}\t{}\t{}",
            row["start"],
            row["end"],
            row["capture"].as_str().ok_or("missing capture name")?,
            row["pattern_index"]
        )?;
    }
    Ok(text)
}

fn yaml_tsv(rows: &[Value], source: &str) -> Result<String> {
    let mut text = String::new();
    writeln!(
        text,
        r#"# {{"source":{{"sha256":"{}","byteLength":{}}}}}"#,
        files::sha256(source.as_bytes()),
        source.len()
    )?;
    // A key can be both a string and a property at the same byte range.
    // Preserve the query cursor's order, including ties and overlaps.
    for row in rows {
        writeln!(
            text,
            "{}\t{}\t{}",
            row["start"],
            row["end"],
            row["capture"].as_str().ok_or("missing capture name")?
        )?;
    }
    Ok(text)
}

fn write_reference(
    manifest: &Value,
    name: &str,
    grammar: &Grammar,
    doc: Option<(&Grammar, &Query)>,
    source_path: &Path,
    output: &Path,
) -> Result<()> {
    let runtime = manifest["runtime"]
        .as_str()
        .ok_or("missing runtime identity")?;
    let source = fs::read_to_string(source_path)?;
    let tree = parse(grammar, &source)?;
    let mut rows = captures(&grammar.query, &tree, &source, 0);
    let filename = source_path
        .file_name()
        .and_then(|file| file.to_str())
        .ok_or("invalid source filename")?;
    let errors = tree.root_node().has_error();
    match name {
        "lua" => {
            let header = format!(
                "# Zed Lua extension {}; grammar {}; runtime {runtime}\n# Source: {filename}; parse_errors={errors}\n",
                grammar.info["queryRevision"]
                    .as_str()
                    .ok_or("missing extension revision")?,
                grammar.info["revision"]
                    .as_str()
                    .ok_or("missing grammar revision")?
            );
            files::write(
                &output.join(format!("{filename}.tsv")),
                lua_tsv(&rows, &header)?,
            )?;
            let (doc_grammar, injection_query) = doc.ok_or("missing Lua documentation grammar")?;
            let (doc_rows, regions, errors) =
                lua_docs(doc_grammar, injection_query, &tree, &source)?;
            if regions > 0 {
                let doc = &manifest["languages"]["emmyluadoc"];
                let header = format!(
                    "# Zed Lua extension {}; injected grammar {}; runtime {runtime}\n# Source: {filename}; injected regions={regions}; regions_with_errors={errors}\n",
                    doc["queryRevision"].as_str().ok_or("missing extension")?,
                    doc["revision"]
                        .as_str()
                        .ok_or("missing documentation revision")?
                );
                files::write(
                    &output.join(format!("{filename}.emmyluadoc.tsv")),
                    lua_tsv(&doc_rows, &header)?,
                )?;
            }
        }
        "python" => {
            if errors {
                return Err(
                    format!("{} has a reference parse error", source_path.display()).into(),
                );
            }
            rows.retain(|row| {
                row["capture"]
                    .as_str()
                    .is_some_and(|name| !name.starts_with('_'))
            });
            rows.sort_by(|left, right| {
                capture_range_order(left, right)
                    .then_with(|| {
                        left["pattern_index"]
                            .as_u64()
                            .cmp(&right["pattern_index"].as_u64())
                    })
                    .then_with(|| left["capture"].as_str().cmp(&right["capture"].as_str()))
            });
            let mut text = String::from("# byte start, byte end, query pattern index, capture\n");
            writeln!(
                text,
                "# source sha256: {}",
                files::sha256(source.as_bytes())
            )?;
            for row in &rows {
                writeln!(
                    text,
                    "{}\t{}\t{}\t{}",
                    row["start"],
                    row["end"],
                    row["pattern_index"],
                    row["capture"].as_str().ok_or("missing capture")?
                )?;
            }
            files::write(&output.join(format!("{filename}.tsv")), text)?;
        }
        "yaml" => {
            files::write(
                &output.join(format!("{filename}.tsv")),
                yaml_tsv(&rows, &source)?,
            )?;
        }
        _ => {
            if name == "toml" {
                rows.sort_by(|a, b| {
                    capture_range_order(a, b)
                        .then_with(|| a["capture"].as_str().cmp(&b["capture"].as_str()))
                });
            }
            let mut record = json!({
                "source_sha256": files::sha256(source.as_bytes()), "parse_has_errors": errors,
                "capture_names": grammar.query.capture_names(), "captures": rows,
            });
            if name == "go" {
                let mut pending = vec![tree.root_node()];
                let mut errors = Vec::new();
                while let Some(node) = pending.pop() {
                    if node.is_error() || node.is_missing() {
                        errors.push((
                            node.start_byte(),
                            node.end_byte(),
                            node.kind(),
                            node.is_missing(),
                        ));
                    }
                    let mut cursor = node.walk();
                    pending.extend(node.children(&mut cursor));
                }
                errors.sort_unstable();
                record["parse_errors"] = json!(errors);
            }
            files::write_json(&output.join(format!("{filename}.json")), &record)?;
        }
    }
    println!("{filename}: {} captures; parse errors={errors}", rows.len());
    Ok(())
}

fn main() -> Result<()> {
    let mut name = None;
    let mut grammars = None;
    let mut output = None;
    let mut sources = Vec::new();
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--language" => name = Some(args.next().ok_or("missing language")?),
            "--grammars" => {
                grammars = Some(PathBuf::from(
                    args.next().ok_or("missing grammars directory")?,
                ))
            }
            "--output" => {
                output = Some(PathBuf::from(
                    args.next().ok_or("missing output directory")?,
                ))
            }
            _ if arg.starts_with('-') => return Err(format!("unknown option {arg}").into()),
            _ => sources.push(PathBuf::from(arg)),
        }
    }
    let name =
        name.ok_or("usage: capture-zed --language NAME --grammars DIR --output DIR SOURCE ...")?;
    if ![
        "go",
        "graphql",
        "lua",
        "markdown",
        "python",
        "rust",
        "toml",
        "typescript",
        "yaml",
    ]
    .contains(&name.as_str())
    {
        return Err("unsupported reference language".into());
    }
    let root = grammars.ok_or("--grammars is required; run prepare-zed.cjs first")?;
    let output = output.ok_or("--output is required")?;
    if sources.is_empty() {
        return Err("at least one source is required".into());
    }
    let manifest: Value = serde_json::from_slice(&fs::read(root.join("manifest.json"))?)?;
    let runtime = manifest["runtime"]
        .as_str()
        .ok_or("missing runtime identity")?;
    let runtime_source = format!(
        "source = \"git+https://github.com/tree-sitter/tree-sitter?rev={runtime}#{runtime}\""
    );
    if !include_str!("Cargo.lock")
        .lines()
        .any(|line| line == runtime_source)
    {
        return Err("source manifest uses a different Tree-sitter runtime pin".into());
    }
    let grammar = load(&root, &name, &manifest)?;
    if name == "markdown" {
        let inline = load(&root, "markdown_inline", &manifest)?;
        return markdown::write_snapshots(grammar, inline, &sources, &output);
    }
    let doc = if name == "lua" {
        Some(load(&root, "emmyluadoc", &manifest)?)
    } else {
        None
    };
    for source in sources {
        write_reference(
            &manifest,
            &name,
            &grammar,
            doc.as_ref().zip(grammar.injections.as_ref()),
            &source,
            &output,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaml_preserves_utf8_byte_offsets_and_equal_range_capture_order() {
        let rows = [
            json!({ "start": 0, "end": 2, "capture": "string" }),
            json!({ "start": 0, "end": 2, "capture": "property" }),
            json!({ "start": 2, "end": 3, "capture": "punctuation.delimiter" }),
            json!({ "start": 4, "end": 5, "capture": "number" }),
        ];
        let snapshot = yaml_tsv(&rows, "é: 1\r\n").unwrap();
        let (header, captures) = snapshot.split_once('\n').unwrap();
        assert_eq!(
            header,
            r#"# {"source":{"sha256":"fcbba9134d6773083da210e6651363380cbfa3c9df3c2e3416661d918431511e","byteLength":7}}"#
        );
        assert_eq!(
            captures,
            "0\t2\tstring\n0\t2\tproperty\n2\t3\tpunctuation.delimiter\n4\t5\tnumber\n"
        );
    }
}
