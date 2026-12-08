//! Capture pinned Zed Markdown queries against the original fixture bytes.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use lumink_reference::files::{self, Result};
use serde_json::{Value, json};
use streaming_iterator::StreamingIterator;
use tree_sitter::{Language, Node, Parser, Point, Query, QueryCursor};

const ZED_REVISION: &str = "b61f33f8b6bf811e640a9e83fede2cf4640ba061";
const QUERIES: [(&str, &str); 4] = [
    (
        "markdown/highlights.scm",
        "3bdbc8cc2ae50b540d470ba016b2a17654e8503c49a114757a0ea41ae24d4dfb",
    ),
    (
        "markdown/injections.scm",
        "47e598555c0c9bc7934826287408adba901fe6e79b9b45ffae125f9ab308f36c",
    ),
    (
        "markdown-inline/highlights.scm",
        "573c2f6b25ecfc99caa9ef5af4f82f363165384d29d81e8809c24658c4a61737",
    ),
    (
        "markdown-inline/injections.scm",
        "afd942f4b8f69e944ee3110f2900d630e0c7e128d08fca8843d7c5934aff4bb0",
    ),
];

#[derive(Debug)]
struct Capture {
    sequence: usize,
    query_language: &'static str,
    layer: usize,
    pattern: usize,
    capture: String,
    node_kind: String,
    start: usize,
    end: usize,
}

impl Capture {
    fn json(&self) -> Value {
        json!({
            "sequence": self.sequence,
            "query_language": self.query_language,
            "layer": self.layer,
            "pattern": self.pattern,
            "capture": self.capture,
            "node_kind": self.node_kind,
            "start": self.start,
            "end": self.end,
        })
    }
}

#[derive(Debug)]
struct Injection {
    host_language: &'static str,
    language: String,
    combined: bool,
    executed: bool,
    start: usize,
    end: usize,
}

impl Injection {
    fn json(&self) -> Value {
        json!({
            "host_language": self.host_language,
            "language": self.language,
            "combined": self.combined,
            "executed": self.executed,
            "start": self.start,
            "end": self.end,
        })
    }
}

struct Collector {
    block: Parser,
    inline: Parser,
    block_highlights: Query,
    block_injections: Query,
    inline_highlights: Query,
    inline_injections: Query,
}

impl Collector {
    fn new(zed: &Path) -> Result<Self> {
        let root = zed.join("crates/grammars/src");
        let mut queries = Vec::new();
        for (path, expected) in QUERIES {
            let bytes = fs::read(root.join(path))?;
            if files::sha256(&bytes) != expected {
                return Err(format!("query checksum mismatch: {path}").into());
            }
            queries.push(String::from_utf8(bytes)?);
        }
        let block_language: Language = tree_sitter_md::LANGUAGE.into();
        let inline_language: Language = tree_sitter_md::INLINE_LANGUAGE.into();
        let mut block = Parser::new();
        let mut inline = Parser::new();
        block.set_language(&block_language)?;
        inline.set_language(&inline_language)?;
        Ok(Self {
            block,
            inline,
            block_highlights: Query::new(&block_language, &queries[0])?,
            block_injections: Query::new(&block_language, &queries[1])?,
            inline_highlights: Query::new(&inline_language, &queries[2])?,
            inline_injections: Query::new(&inline_language, &queries[3])?,
        })
    }

    fn collect(&mut self, id: &str, source: &str) -> Result<Value> {
        let tree = self
            .block
            .parse(source, None)
            .ok_or("block parsing cancelled")?;
        let mut parse_errors = tree.root_node().has_error();
        let mut captures = Vec::new();
        collect_highlights(
            &self.block_highlights,
            tree.root_node(),
            source,
            "markdown",
            0,
            0,
            &mut captures,
        )?;
        let injections = collect_injections(
            &self.block_injections,
            tree.root_node(),
            source,
            "markdown",
            0,
        )?;
        let mut all_injections = Vec::new();
        let mut layer = 1;
        for injection in &injections {
            if !injection.executed {
                continue;
            }
            let start = injection.start;
            let content = &source[start..injection.end];
            self.inline.set_included_ranges(&[tree_sitter::Range {
                start_byte: 0,
                end_byte: content.len(),
                start_point: Point::new(0, 0),
                end_point: point_at_end(content),
            }])?;
            let inline_tree = self
                .inline
                .parse(&source[start..], None)
                .ok_or("inline parsing cancelled")?;
            parse_errors |= inline_tree.root_node().has_error();
            collect_highlights(
                &self.inline_highlights,
                inline_tree.root_node(),
                &source[start..],
                "markdown-inline",
                layer,
                start,
                &mut captures,
            )?;
            all_injections.extend(collect_injections(
                &self.inline_injections,
                inline_tree.root_node(),
                &source[start..],
                "markdown-inline",
                start,
            )?);
            layer += 1;
        }
        all_injections.extend(injections);
        all_injections.sort_by_key(|injection| (injection.start, injection.end));
        captures.sort_by(|left, right| {
            (
                left.start,
                left.end,
                left.layer,
                left.pattern,
                &left.capture,
            )
                .cmp(&(
                    right.start,
                    right.end,
                    right.layer,
                    right.pattern,
                    &right.capture,
                ))
        });
        for capture in &captures {
            if capture.start > capture.end || source.get(capture.start..capture.end).is_none() {
                return Err(format!("{id}: invalid capture boundary: {capture:?}").into());
            }
        }
        Ok(json!({
            "source_sha256": files::sha256(source.as_bytes()),
            "parse_errors": parse_errors,
            "raw_captures": captures.iter().map(Capture::json).collect::<Vec<_>>(),
            "injections": all_injections.iter().map(Injection::json).collect::<Vec<_>>(),
        }))
    }
}

fn point_at_end(source: &str) -> Point {
    let mut point = Point::new(0, 0);
    for byte in source.bytes() {
        if byte == b'\n' {
            point.row += 1;
            point.column = 0;
        } else {
            point.column += 1;
        }
    }
    point
}

fn collect_highlights(
    query: &Query,
    node: Node<'_>,
    source: &str,
    language: &'static str,
    layer: usize,
    offset: usize,
    output: &mut Vec<Capture>,
) -> Result<()> {
    let mut cursor = QueryCursor::new();
    let mut captures = cursor.captures(query, node, source.as_bytes());
    while let Some((matched, index)) = captures.next() {
        let capture = matched.captures()[*index];
        output.push(Capture {
            sequence: output.len(),
            query_language: language,
            layer,
            pattern: matched.pattern_index,
            capture: query.capture_names()[capture.index as usize].to_owned(),
            node_kind: capture.node.kind().to_owned(),
            start: offset + capture.node.start_byte(),
            end: offset + capture.node.end_byte(),
        });
    }
    if cursor.did_exceed_match_limit() {
        return Err("highlight query match limit exceeded".into());
    }
    Ok(())
}

fn collect_injections(
    query: &Query,
    node: Node<'_>,
    source: &str,
    language: &'static str,
    offset: usize,
) -> Result<Vec<Injection>> {
    let content_id = query
        .capture_index_for_name("injection.content")
        .ok_or("missing injection.content")?;
    let language_id = query.capture_index_for_name("injection.language");
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, node, source.as_bytes());
    let mut output = Vec::new();
    while let Some(matched) = matches.next() {
        let mut name = None;
        let mut combined = false;
        for property in query.property_settings(matched.pattern_index) {
            match property.key.as_ref() {
                "injection.language" => name = property.value.as_deref().map(str::to_owned),
                "injection.combined" => combined = true,
                _ => {}
            }
        }
        if name.is_none() {
            name = matched
                .captures()
                .iter()
                .find(|capture| Some(capture.index) == language_id)
                .map(|capture| {
                    let raw = &source[capture.node.byte_range()];
                    raw.rsplit('.').next().unwrap_or(raw).to_owned()
                });
        }
        let Some(name) = name else {
            continue;
        };
        for content in matched
            .captures()
            .iter()
            .filter(|capture| capture.index == content_id)
        {
            output.push(Injection {
                host_language: language,
                executed: name == "markdown-inline",
                language: name.clone(),
                combined,
                start: offset + content.node.start_byte(),
                end: offset + content.node.end_byte(),
            });
        }
    }
    if cursor.did_exceed_match_limit() {
        return Err("injection query match limit exceeded".into());
    }
    Ok(output)
}

fn run() -> Result<()> {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../languages/markdown/tests");
    let mut inputs = tests.join("inputs");
    let mut output = tests.join("snapshots/zed");
    let mut args = env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or("expected directory after flag")?;
        match flag.as_str() {
            "--inputs" => inputs = value.into(),
            "--output" => output = value.into(),
            _ => return Err(format!("unknown option: {flag}").into()),
        }
    }
    let zed =
        PathBuf::from(env::var_os("ZED_PATH").ok_or_else(|| {
            format!("set ZED_PATH to Zed {ZED_REVISION} with its Markdown queries")
        })?);
    let mut collector = Collector::new(&zed)?;
    let mut paths: Vec<_> = fs::read_dir(inputs)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<std::io::Result<_>>()?;
    paths.sort();
    for path in paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "md"))
    {
        let name = path
            .file_name()
            .unwrap()
            .to_str()
            .ok_or("invalid filename")?;
        let record = collector.collect(name, &fs::read_to_string(path)?)?;
        files::write_json(&output.join(format!("{name}.json")), &record)?;
    }
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("capture-zed-markdown: {error}");
        std::process::exit(1);
    }
}
