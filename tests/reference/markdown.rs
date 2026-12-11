//! Capture pinned Zed Markdown queries against the original fixture bytes.

use std::{
    fs,
    path::{Path, PathBuf},
};

use lumink_reference::files::{self, Result};
use serde_json::{Value, json};
use streaming_iterator::StreamingIterator;
use tree_sitter::{Node, Parser, Point, Query, QueryCursor};

use crate::Grammar;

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
    fn new(block: Grammar, inline: Grammar) -> Result<Self> {
        let mut block_parser = Parser::new();
        let mut inline_parser = Parser::new();
        block_parser.set_language(&block.language)?;
        inline_parser.set_language(&inline.language)?;
        Ok(Self {
            block: block_parser,
            inline: inline_parser,
            block_highlights: block.query,
            block_injections: block
                .injections
                .ok_or("missing Markdown block injections")?,
            inline_highlights: inline.query,
            inline_injections: inline
                .injections
                .ok_or("missing Markdown inline injections")?,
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

pub(super) fn write_snapshots(
    block: Grammar,
    inline: Grammar,
    sources: &[PathBuf],
    output: &Path,
) -> Result<()> {
    let mut collector = Collector::new(block, inline)?;
    for path in sources {
        let name = path
            .file_name()
            .and_then(|file| file.to_str())
            .ok_or("invalid filename")?;
        let mut record = collector.collect(name, &fs::read_to_string(path)?)?;
        // Keep snapshot key order independent of serde_json feature unification.
        record.sort_all_objects();
        files::write_json(&output.join(format!("{name}.json")), &record)?;
    }
    Ok(())
}
