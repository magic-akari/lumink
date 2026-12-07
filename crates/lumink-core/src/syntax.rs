//! Syntax representations emitted alongside a language's semantic stream.

use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

use crate::{ByteRange, InvalidOutput};

/// Select the syntax vocabulary for combined highlighting.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SyntaxMode {
    #[default]
    Zed,
    Vscode,
}

type Scopes = Arc<[&'static str]>;

type LayerScopes = &'static [&'static str];

struct Boundary {
    offset: u32,
    layer: usize,
    start: bool,
}

/// Assemble parser-owned context and token layers into complete scope stacks.
/// Register parents before children, including a root scope over the source.
/// Layer ranges are checked against the source before any runs are assembled.
#[derive(Default)]
pub struct VscodeSyntaxBuilder {
    layers: Vec<LayerScopes>,
    boundaries: Vec<Boundary>,
    invalid_layer: Option<usize>,
}

impl VscodeSyntaxBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register one region. Empty ranges and scope lists have no effect.
    /// Reversed ranges are rejected by [`Self::finish`].
    pub fn push_layer(&mut self, range: ByteRange, scopes: LayerScopes) {
        if range.start == range.end || scopes.is_empty() {
            return;
        }
        let id = self.layers.len();
        self.layers.push(scopes);
        if range.start > range.end {
            self.invalid_layer.get_or_insert(id);
            return;
        }
        self.boundaries.push(Boundary {
            offset: range.start,
            layer: id,
            start: true,
        });
        self.boundaries.push(Boundary {
            offset: range.end,
            layer: id,
            start: false,
        });
    }

    /// Emit disjoint runs, excluding physical CR/LF as TextMate does.
    /// Returns [`InvalidOutput::SourceTooLarge`] when offsets cannot fit u32.
    /// Returns [`InvalidOutput::VscodeLayer`] for reversed, out-of-source, or
    /// non-UTF-8-boundary ranges, rather than clipping or dropping them.
    pub fn finish(mut self, source: &str) -> Result<VscodeSyntax, InvalidOutput> {
        u32::try_from(source.len()).map_err(|_| InvalidOutput::SourceTooLarge)?;
        if let Some(index) = self
            .boundaries
            .iter()
            .filter(|boundary| !source.is_char_boundary(boundary.offset as usize))
            .map(|boundary| boundary.layer)
            .chain(self.invalid_layer)
            .min()
        {
            return Err(InvalidOutput::VscodeLayer(index));
        }
        self.boundaries
            .sort_unstable_by_key(|boundary| boundary.offset);
        let mut syntax = VscodeSyntax::new();
        let mut active = BTreeSet::new();
        let mut scopes = Vec::new();
        let mut scopes_dirty = false;
        let mut start = 0;
        let mut next_boundary = 0;
        for offset in 0..=source.len() {
            let boundary = self
                .boundaries
                .get(next_boundary)
                .is_some_and(|boundary| boundary.offset as usize == offset);
            let newline = matches!(source.as_bytes().get(offset), Some(b'\r' | b'\n'));
            if !boundary && !newline && offset != source.len() {
                continue;
            }
            if start < offset {
                // Boundaries on CR/LF can change many enclosing layers without
                // emitting text. Materialize their stack only for an actual run.
                if scopes_dirty {
                    scopes.clear();
                    for &id in &active {
                        scopes.extend_from_slice(self.layers[id]);
                    }
                    scopes_dirty = false;
                }
                syntax.push(start as u32..offset as u32, &scopes);
            }
            if boundary {
                // All events at this position settle before the next run.
                // Layer IDs preserve registration order in the resulting stack.
                while let Some(event) = self.boundaries.get(next_boundary)
                    && event.offset as usize == offset
                {
                    if event.start {
                        active.insert(event.layer);
                    } else {
                        active.remove(&event.layer);
                    }
                    next_boundary += 1;
                }
                scopes_dirty = true;
            }
            start = offset + usize::from(newline);
        }
        Ok(syntax)
    }
}

/// Ordered, disjoint byte ranges with their complete outermost-to-innermost
/// TextMate scope stacks. Equal stacks share storage throughout the document.
#[derive(Debug, Default)]
pub struct VscodeSyntax {
    ids: HashMap<Scopes, usize>,
    pub(crate) stacks: Vec<Scopes>,
    pub(crate) ranges: Vec<(ByteRange, usize)>,
}

impl VscodeSyntax {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Append one parser-emitted run over the original UTF-8 source.
    pub fn push(&mut self, range: ByteRange, scopes: &[&'static str]) {
        let id = match self.ids.get(scopes) {
            Some(&id) => id,
            None => {
                let id = self.stacks.len();
                let scopes = Scopes::from(scopes);
                self.ids.insert(Arc::clone(&scopes), id);
                self.stacks.push(scopes);
                id
            }
        };
        self.ranges.push((range, id));
    }

    pub fn runs(&self) -> impl ExactSizeIterator<Item = (ByteRange, &[&'static str])> {
        self.ranges
            .iter()
            .map(|(range, id)| (range.clone(), self.stacks[*id].as_ref()))
    }

    pub(crate) fn normalize(
        &mut self,
        valid: impl Fn(&ByteRange) -> bool,
    ) -> Result<(), InvalidOutput> {
        for (index, (range, id)) in self.ranges.iter().enumerate() {
            if !valid(range) || self.stacks[*id].is_empty() {
                return Err(InvalidOutput::VscodeRun(index));
            }
        }
        if !self.ranges.is_sorted_by_key(|(range, _)| range.start) {
            self.ranges.sort_by_key(|(range, _)| range.start);
        }
        if let Some(index) = self
            .ranges
            .windows(2)
            .position(|pair| pair[0].0.end > pair[1].0.start)
        {
            return Err(InvalidOutput::VscodeOverlap(index + 1));
        }
        // A validated document is read-only. Retain the indexed stacks, and
        // release the lookup table used during collection.
        self.ids = HashMap::new();
        Ok(())
    }
}
