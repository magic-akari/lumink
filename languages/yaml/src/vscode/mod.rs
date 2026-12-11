//! Build the enclosing regions first so each token's scopes follow its parents.
use crate::{
    parser::{self, CollectionKind, Event, EventKind, EventSink},
    token::{self, Kind},
};
use lumink_core::{InvalidOutput, VscodeSyntax};
use structure::{Structure, SyntaxEvent};

mod layer;
mod structure;
mod tag;

#[derive(Clone, Copy, Default)]
struct Context {
    has_escapes: bool,
    multiline: bool,
    flow: bool,
    mapping: bool,
    reserved_word: Option<tag::ReservedWord>,
    version: Option<tag::Version>,
    is_key: bool,
}

fn line_breaks(token: &str) -> impl Iterator<Item = usize> + '_ {
    token
        .bytes()
        .enumerate()
        .filter_map(|(i, b)| matches!(b, b'\r' | b'\n').then_some(i))
}

#[derive(Default)]
struct Writer<'a> {
    source: &'a str,
    structure: Structure,
    cursor: usize,
    document: bool,
    facts: Vec<(Kind, usize, usize, Context)>,
}

impl Writer<'_> {
    // Uncovered whitespace has no token; consume it before applying the next
    // parser event so ownership remains with the currently open scopes.
    fn gap(&mut self, end: usize) {
        if end <= self.cursor {
            return;
        }
        let bytes = self.source.as_bytes();
        while self.cursor < end {
            let start = self.cursor;
            let event = match bytes[start] {
                b'\r' | b'\n' => {
                    self.cursor += 1;
                    if bytes.get(start..start + 2) == Some(b"\r\n") && self.cursor < end {
                        self.cursor += 1;
                    }
                    SyntaxEvent::LineBreak
                }
                b' ' | b'\t' => {
                    self.cursor += 1;
                    while self.cursor < end && matches!(bytes[self.cursor], b' ' | b'\t') {
                        self.cursor += 1;
                    }
                    SyntaxEvent::Whitespace
                }
                _ => {
                    self.cursor += 1;
                    continue;
                }
            };
            self.structure
                .visit(self.source, event, start, self.cursor, false);
        }
    }

    fn begin(&mut self, at: usize) {
        if !self.document {
            self.structure
                .visit(self.source, SyntaxEvent::DocumentStart, at, at, false);
            self.document = true;
        }
    }

    fn end(&mut self, at: usize) {
        if self.document {
            self.structure
                .visit(self.source, SyntaxEvent::DocumentEnd, at, at, false);
            self.document = false;
        }
    }
}

impl EventSink for Writer<'_> {
    fn emit(&mut self, event: Event) {
        let start = event.range.start;
        let end = event.range.end;
        self.gap(start);
        match event.kind {
            EventKind::DocumentStart => {
                self.end(start);
                self.begin(start);
            }
            EventKind::DocumentEnd => self.end(start),
            EventKind::Directive | EventKind::Comment => {}
            _ => self.begin(start),
        }

        // The closing bracket belongs to the collection being closed.
        // Opening delimiters and other tokens use the updated context.
        let closing = event.kind == EventKind::CollectionEnd;
        let before = closing.then(|| self.structure.context());
        if let Some(transition) = transition(&event) {
            self.structure
                .visit(self.source, transition, start, end, event.is_key);
        }
        if let Some(kind) = token::classify(self.source, &event) {
            let mut context = before.unwrap_or_else(|| self.structure.context());
            if let EventKind::Scalar(scalar) = event.kind {
                context.multiline = scalar.multiline;
                context.has_escapes = scalar.has_escapes;
            }
            self.facts.push((kind, start, end, context));
        }
        self.cursor = end;
    }
}

/// TextMate also has implicit document boundaries and whitespace transitions.
/// The syntax parser reports only explicit markers and source-backed nodes.
fn transition(event: &Event) -> Option<SyntaxEvent> {
    Some(match event.kind {
        EventKind::Directive => SyntaxEvent::Directive,
        EventKind::Comment => SyntaxEvent::Comment,
        EventKind::CollectionStart { kind, style } => SyntaxEvent::CollectionStart {
            mapping: kind == CollectionKind::Mapping,
            style,
        },
        EventKind::CollectionEnd => SyntaxEvent::CollectionEnd,
        EventKind::Scalar(scalar) => SyntaxEvent::Scalar(scalar),
        EventKind::BlockBody(body) => SyntaxEvent::BlockBody(body),
        EventKind::BlockHeader => SyntaxEvent::BlockHeader,
        EventKind::MappingKey => SyntaxEvent::MappingKey,
        EventKind::MappingValue => SyntaxEvent::MappingValue,
        EventKind::FlowEntry => SyntaxEvent::FlowEntry,
        EventKind::Tag | EventKind::Anchor | EventKind::Alias if event.is_key => {
            SyntaxEvent::KeyProperty
        }
        EventKind::Tag
        | EventKind::Anchor
        | EventKind::Alias
        | EventKind::SequenceEntry
        | EventKind::DocumentStart
        | EventKind::DocumentEnd => return None,
    })
}

pub(super) fn project(source: &str) -> Result<VscodeSyntax, InvalidOutput> {
    let size = u32::try_from(source.len()).map_err(|_| InvalidOutput::SourceTooLarge)?;
    let mut writer = Writer {
        source,
        ..Writer::default()
    };
    parser::parse(source, &mut writer);
    writer.gap(source.len());
    writer.end(source.len());
    writer.structure.visit(
        source,
        SyntaxEvent::StreamEnd,
        source.len(),
        source.len(),
        false,
    );

    let mut builder = writer.structure.into_builder(size);
    for (kind, start, end, context) in writer.facts {
        layer::write(source, kind, start, end, context, &mut builder);
    }
    builder.finish(source)
}
