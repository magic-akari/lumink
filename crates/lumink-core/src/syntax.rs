//! Syntax representations emitted alongside a language's semantic stream.

use std::{collections::HashMap, num::NonZeroU32, sync::OnceLock};

use crate::{ByteRange, InvalidOutput};

/// Select the syntax vocabulary for combined highlighting.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SyntaxMode {
    #[default]
    Zed,
    Vscode,
}

type LayerScopes = &'static [&'static str];

struct Layer {
    range: ByteRange,
    scopes: LayerScopes,
}

// Even indices open a layer, odd indices close it. The dense schedule
// uses these indices as links without allocating two records per layer.
#[derive(Clone, Copy)]
struct Boundary(usize);

impl Boundary {
    fn start(layer: usize) -> Self {
        Self(2 * layer)
    }

    fn end(layer: usize) -> Self {
        Self(2 * layer + 1)
    }

    fn from_link(link: u32) -> Option<Self> {
        link.checked_sub(1).map(|i| Self(i as usize))
    }

    fn layer(self) -> usize {
        self.0 / 2
    }

    fn is_start(self) -> bool {
        self.0.is_multiple_of(2)
    }
}

// The heads and links of a dense schedule have the same lifetime. Small
// inputs fit on the stack, larger ones need only a single allocation.
#[derive(Default)]
struct BoundaryStorage {
    inline: [u32; 32],
    heap: Vec<u32>,
}

impl BoundaryStorage {
    fn links(&mut self, len: usize) -> &mut [u32] {
        if len <= self.inline.len() {
            &mut self.inline[..len]
        } else {
            self.heap = vec![0; len];
            &mut self.heap
        }
    }
}

// Dense source offsets allow a linear schedule without comparison sorting.
enum BoundaryOrder<'a> {
    Dense {
        heads: &'a [u32],
        next: &'a [u32],
    },
    Sorted {
        events: Vec<(u32, Boundary)>,
        cursor: usize,
    },
}

impl<'a> BoundaryOrder<'a> {
    fn new(layers: &[Layer], source_len: usize, storage: &'a mut BoundaryStorage) -> Self {
        let count = layers.len() * 2;
        // Only allocate per-byte indices for moderately sized, dense inputs.
        if source_len <= 4 * 1024 * 1024 && source_len / 8 <= count && count < u32::MAX as usize {
            let links = storage.links(source_len + 1 + count);
            let (heads, next) = links.split_at_mut(source_len + 1);
            let mut prepend = |offset: u32, event: Boundary| {
                next[event.0] = std::mem::replace(&mut heads[offset as usize], event.0 as u32 + 1);
            };
            // At a shared offset close children first, then open parents
            // first. Adjacent and nested spans need only pops and pushes.
            for (id, layer) in layers.iter().enumerate().rev() {
                prepend(layer.range.start, Boundary::start(id));
            }
            for (id, layer) in layers.iter().enumerate() {
                prepend(layer.range.end, Boundary::end(id));
            }
            Self::Dense { heads, next }
        } else {
            let mut events = Vec::with_capacity(count);
            for (id, layer) in layers.iter().enumerate() {
                events.push((layer.range.start, Boundary::start(id)));
                events.push((layer.range.end, Boundary::end(id)));
            }
            // Use the dense schedule's nesting order at coincident offsets.
            // Deep layers sharing an endpoint then use stack pushes and pops.
            events.sort_unstable_by_key(|&(offset, event)| {
                let layer = event.layer();
                if event.is_start() {
                    (offset, true, layer)
                } else {
                    (offset, false, !layer)
                }
            });
            Self::Sorted { events, cursor: 0 }
        }
    }

    /// Find the next layer boundary, line break or end of input.
    fn next_offset(&self, bytes: &[u8], from: usize) -> usize {
        match self {
            Self::Dense { heads, .. } => (from..bytes.len())
                .find(|&at| heads[at] != 0 || matches!(bytes[at], b'\r' | b'\n'))
                .unwrap_or(bytes.len()),
            Self::Sorted { events, cursor } => {
                // In a sparse gap only CR/LF can split a run.
                let end = events.get(*cursor).map_or(bytes.len(), |e| e.0 as usize);
                bytes[from..end]
                    .iter()
                    .position(|b| matches!(b, b'\r' | b'\n'))
                    .map_or(end, |n| from + n)
            }
        }
    }

    fn first(&self, offset: usize) -> Option<Boundary> {
        match self {
            Self::Dense { heads, .. } => Boundary::from_link(heads[offset]),
            Self::Sorted { events, cursor } => events
                .get(*cursor)
                .filter(|(at, _)| *at as usize == offset)
                .map(|&(_, event)| event),
        }
    }

    fn advance(&mut self, event: Boundary, offset: usize) -> Option<Boundary> {
        match self {
            Self::Dense { next, .. } => Boundary::from_link(next[event.0]),
            Self::Sorted { cursor, .. } => {
                *cursor += 1;
                self.first(offset)
            }
        }
    }
}

/// One successful transition from a parent path through a static layer.
/// Equal pointers and lengths are sufficient to reuse the result. Misses
/// always go through the same value-based interner, even for equal slices.
#[derive(Clone, Copy)]
struct Edge {
    parent: usize,
    scopes: LayerScopes,
    path: usize,
}

impl Edge {
    const EMPTY: Self = Self {
        parent: 0,
        scopes: &[],
        path: 0,
    };

    #[inline]
    fn resolve(
        entries: &mut [Self],
        syntax: &mut VscodeSyntax,
        parent: usize,
        scopes: LayerScopes,
    ) -> usize {
        if entries.is_empty() {
            return syntax.descend(parent, scopes);
        }
        let address = scopes.as_ptr().addr() / size_of::<&str>();
        let mixed = address ^ (address >> 8) ^ parent.wrapping_mul(0x9e37_79b9);
        let mask = entries.len() - 1;
        let first = mixed & mask;
        let alternate = (first + 1) & mask;
        for index in [first, alternate] {
            let entry = entries[index];
            if entry.parent == parent && std::ptr::eq(entry.scopes, scopes) {
                return entry.path;
            }
        }
        let path = syntax.descend(parent, scopes);
        let index = if entries[first].path != 0 && entries[alternate].path == 0 {
            alternate
        } else {
            first
        };
        entries[index] = Self {
            parent,
            scopes,
            path,
        };
        path
    }
}

/// A layer's path is stable until the first change to one of its ancestors.
/// Resolve only the suffix that survives to the next nonempty interval.
struct ActiveLayers<'a> {
    layers: &'a [Layer],
    active: Vec<(usize, usize)>,
    resolved: usize,
    edges: Vec<Edge>,
}

impl<'a> ActiveLayers<'a> {
    fn new(layers: &'a [Layer]) -> Self {
        Self {
            layers,
            active: Vec::new(),
            resolved: 0,
            edges: if layers.len() < 64 {
                Vec::new()
            } else {
                vec![Edge::EMPTY; (layers.len() / 2).min(256).next_power_of_two()]
            },
        }
    }

    fn apply(&mut self, event: Boundary) {
        let layer = event.layer();
        if event.is_start() {
            if self.active.last().is_none_or(|last| last.0 < layer) {
                self.active.push((layer, 0));
                return;
            }
            let pos = self.active.partition_point(|item| item.0 < layer);
            self.active.insert(pos, (layer, 0));
            self.resolved = self.resolved.min(pos);
        } else if self.active.last().is_some_and(|last| last.0 == layer) {
            self.active.pop();
            self.resolved = self.resolved.min(self.active.len());
        } else {
            let pos = self.active.partition_point(|item| item.0 < layer);
            self.active.remove(pos);
            self.resolved = self.resolved.min(pos);
        }
    }

    #[inline]
    fn emit(&mut self, syntax: &mut VscodeSyntax, range: ByteRange) {
        let (prefix, suffix) = self.active.split_at_mut(self.resolved);
        let mut id = prefix.last().map_or(0, |last| last.1);
        for (layer, path) in suffix {
            id = Edge::resolve(&mut self.edges, syntax, id, self.layers[*layer].scopes);
            *path = id;
        }
        self.resolved = self.active.len();
        syntax.ranges.push((range, id));
    }
}

/// Assemble parser-owned context and token layers into complete scope stacks.
/// Register parents before children, including a root scope over the source.
/// Exact runs can be supplied before, between or after the layers.
#[derive(Default)]
pub struct VscodeSyntaxBuilder {
    layers: Vec<Layer>,
    // Keep the context cache out of builders that only register layers.
    exact: Option<Box<ExactRuns>>,
}

impl VscodeSyntaxBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register one region. Empty ranges and scope lists have no effect.
    /// Reversed ranges are rejected by [`Self::finish`].
    #[inline]
    pub fn push_layer(&mut self, range: ByteRange, scopes: LayerScopes) {
        if range.start == range.end || scopes.is_empty() {
            return;
        }
        self.layers.push(Layer { range, scopes });
    }

    /// Supply a complete stack that replaces all layers over this range.
    /// Exact runs must be nonempty, disjoint and in source order. They may
    /// cross layer boundaries but must not include line breaks.
    pub fn push_run(&mut self, range: ByteRange, scopes: &[&'static str]) {
        self.exact
            .get_or_insert_default()
            .syntax
            .push(range, scopes);
    }

    /// Supply an exact run for a recurring parser context.
    ///
    /// Each pair of zero-based depth and key (such as the opening node's
    /// index) must identify one stack within this builder. A sibling replaces
    /// the cached entry at its depth. The closure runs only on a cache miss.
    /// The same range requirements apply as for [`Self::push_run`].
    #[inline]
    pub fn push_run_in_context<'a>(
        &mut self,
        range: ByteRange,
        depth: usize,
        key: usize,
        scopes: impl FnOnce() -> &'a [&'static str],
    ) {
        let runs = self.exact.get_or_insert_default();
        let cached = if depth < INLINE_LEVELS {
            runs.levels[depth]
        } else {
            runs.deeper.get(depth - INLINE_LEVELS).copied().flatten()
        };
        let id = match cached {
            Some(entry) if entry.key as usize == key => (entry.stack.get() - 1) as usize,
            _ => runs.resolve(depth, key, scopes()),
        };
        runs.syntax.ranges.push((range, id));
    }

    /// Emit disjoint runs, excluding physical CR/LF as TextMate does.
    /// Returns [`InvalidOutput::SourceTooLarge`] when offsets cannot fit u32,
    /// [`InvalidOutput::VscodeRun`] for invalid exact runs or empty stacks,
    /// and [`InvalidOutput::VscodeLayer`] for invalid layer ranges.
    /// All ranges must lie on UTF-8 boundaries within the source.
    pub fn finish(self, source: &str) -> Result<VscodeSyntax, InvalidOutput> {
        u32::try_from(source.len()).map_err(|_| InvalidOutput::SourceTooLarge)?;
        if let Some(runs) = &self.exact {
            runs.validate(source)?;
        }
        if let Some(index) = self.layers.iter().position(|layer| {
            let range = &layer.range;
            range.start > range.end
                || !source.is_char_boundary(range.start as usize)
                || !source.is_char_boundary(range.end as usize)
        }) {
            return Err(InvalidOutput::VscodeLayer(index));
        }
        let mut syntax = self.exact.map(|runs| runs.syntax).unwrap_or_default();
        if syntax.ranges.is_empty() {
            Self::sweep(&self.layers, source, &mut syntax, std::iter::empty());
        } else {
            // Every exact run survives the sweep. Keep its interned path and
            // start the output buffer at the capacity already needed for runs.
            let runs = std::mem::take(&mut syntax.ranges);
            syntax.ranges.reserve(runs.capacity());
            Self::sweep(&self.layers, source, &mut syntax, runs.into_iter());
        }
        Ok(syntax)
    }

    // The empty iterator removes run merging from the layer-only path.
    fn sweep(
        layers: &[Layer],
        source: &str,
        syntax: &mut VscodeSyntax,
        runs: impl Iterator<Item = (ByteRange, usize)>,
    ) {
        let mut storage = BoundaryStorage::default();
        let mut order = BoundaryOrder::new(layers, source.len(), &mut storage);
        let mut active = ActiveLayers::new(layers);
        let mut runs = runs.peekable();
        let mut cursor = 0;
        let bytes = source.as_bytes();
        let mut offset = order.next_offset(bytes, 0);
        loop {
            let end = offset as u32;
            while let Some((range, id)) = runs.next_if(|(range, _)| range.start < end) {
                if cursor < range.start {
                    active.emit(syntax, cursor..range.start);
                }
                cursor = range.end;
                syntax.ranges.push((range, id));
            }
            if cursor < end {
                active.emit(syntax, cursor..end);
            }
            if offset == bytes.len() {
                break;
            }

            let mut next = order.first(offset);
            while let Some(event) = next {
                active.apply(event);
                next = order.advance(event, offset);
            }
            // An exact run may already have advanced past several boundaries.
            cursor = cursor.max(end + u32::from(matches!(bytes[offset], b'\r' | b'\n')));
            offset = order.next_offset(bytes, offset + 1);
        }
    }
}

// A cache entry fits in eight bytes, including the empty state. Indices
// outside this representation still go through the full stack interner.
#[derive(Clone, Copy)]
struct ContextStack {
    key: u32,
    stack: NonZeroU32,
}

const INLINE_LEVELS: usize = 32;

impl ContextStack {
    fn new(key: usize, id: usize) -> Option<Self> {
        Some(Self {
            key: u32::try_from(key).ok()?,
            stack: NonZeroU32::new(u32::try_from(id + 1).ok()?)?,
        })
    }
}

#[derive(Default)]
struct ExactRuns {
    syntax: VscodeSyntax,
    levels: [Option<ContextStack>; INLINE_LEVELS],
    deeper: Vec<Option<ContextStack>>,
}

impl ExactRuns {
    fn resolve(&mut self, depth: usize, key: usize, scopes: &[&'static str]) -> usize {
        let id = self.syntax.stack_id(scopes);
        let entry = ContextStack::new(key, id);
        if depth < INLINE_LEVELS {
            self.levels[depth] = entry;
        } else {
            let index = depth - INLINE_LEVELS;
            // Grow in blocks as we descend. A sparse depth alone must not
            // force an allocation larger than the number of observed runs.
            if index >= self.deeper.len() {
                if index > self.syntax.ranges.len() {
                    return id;
                }
                self.deeper
                    .resize((index + 1).next_multiple_of(INLINE_LEVELS), None);
            }
            self.deeper[index] = entry;
        }
        id
    }

    fn validate(&self, source: &str) -> Result<(), InvalidOutput> {
        let mut end = 0;
        for (index, (range, id)) in self.syntax.ranges.iter().enumerate() {
            if range.start < end
                || range.start >= range.end
                || *id == 0
                || !source.is_char_boundary(range.start as usize)
                || !source.is_char_boundary(range.end as usize)
                || source.as_bytes()[range.start as usize..range.end as usize]
                    .iter()
                    .any(|b| matches!(b, b'\r' | b'\n'))
            {
                return Err(InvalidOutput::VscodeRun(index));
            }
            end = range.end;
        }
        Ok(())
    }
}

/// One node per distinct scope path. The virtual root is index zero.
#[derive(Debug)]
struct Prefix {
    parent: usize,
    scope: &'static str,
    first: usize,
    next: usize,
}

/// Contiguous scope slices for callers of `runs`. A branch can borrow its
/// slice from the beginning of any leaf below it, including nested branches.
#[derive(Debug)]
struct FlatStacks {
    scopes: Vec<&'static str>,
    paths: Vec<FlatPath>,
}

#[derive(Debug, Default)]
struct FlatPath {
    offset: usize,
    depth: usize,
}

impl FlatStacks {
    fn new(nodes: &[Prefix]) -> Self {
        // Parents always precede children. Compute depths and identify leaves
        // before allocating the shared slice, without scanning any runs.
        const LEAF: usize = usize::MAX;
        let mut paths = Vec::with_capacity(nodes.len() + 1);
        paths.push(FlatPath::default());
        for node in nodes {
            let parent = &mut paths[node.parent];
            parent.offset = 0;
            let depth = parent.depth + 1;
            paths.push(FlatPath {
                offset: LEAF,
                depth,
            });
        }
        let size = paths
            .iter()
            .filter(|p| p.offset == LEAF)
            .map(|p| p.depth)
            .sum();
        let mut scopes = Vec::with_capacity(size);
        for id in 1..paths.len() {
            if paths[id].offset != LEAF {
                continue;
            }
            let start = scopes.len();
            let mut path = id;
            while path != 0 {
                paths[path].offset = start;
                let node = &nodes[path - 1];
                scopes.push(node.scope);
                path = node.parent;
            }
            scopes[start..].reverse();
        }
        Self { scopes, paths }
    }

    #[inline]
    fn get(&self, id: usize) -> &[&'static str] {
        let path = &self.paths[id];
        &self.scopes[path.offset..path.offset + path.depth]
    }
}

/// Ordered, disjoint byte ranges with their complete outermost-to-innermost
/// TextMate scope stacks. Equal prefixes share storage throughout the document.
#[derive(Debug, Default)]
pub struct VscodeSyntax {
    nodes: Vec<Prefix>,
    root: usize,
    wide: HashMap<(usize, &'static str), usize>,
    flat: OnceLock<FlatStacks>,
    pub(crate) ranges: Vec<(ByteRange, usize)>,
}

impl VscodeSyntax {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    fn child(&mut self, parent: usize, name: &'static str) -> usize {
        let first = if parent == 0 {
            self.root
        } else {
            self.nodes[parent - 1].first
        };
        let mut at = first;
        // A short sibling list handles small vocabularies without a hash table.
        for _ in 0..8 {
            if at == 0 {
                let id = self.nodes.len() + 1;
                self.nodes.push(Prefix {
                    parent,
                    scope: name,
                    first: 0,
                    next: first,
                });
                if parent == 0 {
                    self.root = id;
                } else {
                    self.nodes[parent - 1].first = id;
                }
                return id;
            }
            let node = &self.nodes[at - 1];
            if std::ptr::eq(node.scope, name) || node.scope == name {
                return at;
            }
            at = node.next;
        }
        self.wide_child(parent, name)
    }

    fn wide_child(&mut self, parent: usize, name: &'static str) -> usize {
        *self.wide.entry((parent, name)).or_insert_with(|| {
            self.nodes.push(Prefix {
                parent,
                scope: name,
                first: 0,
                next: 0,
            });
            self.nodes.len()
        })
    }

    fn stack_id(&mut self, scopes: &[&'static str]) -> usize {
        self.descend(0, scopes)
    }

    fn descend(&mut self, parent: usize, scopes: &[&'static str]) -> usize {
        scopes.iter().fold(parent, |id, &name| self.child(id, name))
    }

    /// Append one parser-emitted run over the original UTF-8 source.
    pub fn push(&mut self, range: ByteRange, scopes: &[&'static str]) {
        self.flat.take();
        let id = self.stack_id(scopes);
        self.ranges.push((range, id));
    }

    fn ancestors(&self, id: usize) -> impl Iterator<Item = &'static str> + Clone + '_ {
        std::iter::successors(Some(id), |&id| {
            id.checked_sub(1).map(|n| self.nodes[n].parent)
        })
        .take_while(|&id| id != 0)
        .map(|id| self.nodes[id - 1].scope)
    }

    /// Return the complete stacks in document order. Reading the first item
    /// builds a contiguous view for the whole document. Calling `runs().len()`
    /// or composing a theme does not build this view.
    pub fn runs(&self) -> impl ExactSizeIterator<Item = (ByteRange, &[&'static str])> {
        let mut flat = self.flat.get();
        self.ranges.iter().map(move |(range, id)| {
            let stacks =
                *flat.get_or_insert_with(|| self.flat.get_or_init(|| FlatStacks::new(&self.nodes)));
            (range.clone(), stacks.get(*id))
        })
    }

    pub(crate) fn styles(
        &self,
        theme: &crate::PreparedTheme<'_>,
    ) -> Vec<Option<crate::StylePatch>> {
        let mut styles = Vec::with_capacity(self.nodes.len() + 1);
        styles.push(None);
        for node in &self.nodes {
            let inherited = styles[node.parent].unwrap_or_default();
            let style = theme.vscode_step(inherited, node.scope, self.ancestors(node.parent));
            styles.push((style != crate::StylePatch::default()).then_some(style));
        }
        styles
    }

    pub(crate) fn normalize(
        &mut self,
        valid: impl Fn(&ByteRange) -> bool,
    ) -> Result<(), InvalidOutput> {
        for (index, (range, id)) in self.ranges.iter().enumerate() {
            if !valid(range) || *id == 0 {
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
        self.wide = HashMap::new();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_spans_keep_tuple_lengths_and_layer_order() {
        // Revisit the first slice after changing its length and its address.
        static NAMES: [&str; 65] = {
            let mut names = ["first"; 65];
            names[1] = "second";
            names[64] = "third";
            names
        };
        // Exercise dense and sparse runs.
        for (repeats, width) in [(1, 4), (16, 64), (16, 4096)] {
            let source = "x".repeat(width);
            let mut builder = VscodeSyntaxBuilder::new();
            builder.push_layer(0..4 * repeats, &["root"]);
            for n in 0..repeats {
                let i = n * 4;
                builder.push_layer(i..i + 1, &NAMES[..1]);
                builder.push_layer(i + 1..i + 2, &NAMES[..2]);
                builder.push_layer(i + 2..i + 3, &NAMES[64..]);
                builder.push_layer(i + 3..i + 4, &NAMES[..1]);
                builder.push_layer(i + 1..i + 3, &["inner"]);
            }
            let syntax = builder.finish(&source).unwrap();
            let mut runs = syntax.runs();
            for n in 0..repeats {
                let i = n * 4;
                assert_eq!(runs.next(), Some((i..i + 1, &["root", "first"][..])));
                assert_eq!(
                    runs.next(),
                    Some((i + 1..i + 2, &["root", "first", "second", "inner"][..]))
                );
                assert_eq!(
                    runs.next(),
                    Some((i + 2..i + 3, &["root", "third", "inner"][..]))
                );
                assert_eq!(runs.next(), Some((i + 3..i + 4, &["root", "first"][..])));
            }
        }
    }

    #[test]
    fn prefix_ids_survive_appending_deeper_paths() {
        let mut syntax = VscodeSyntax::new();
        let names = ["scope"; 16];
        for len in 1..=names.len() {
            assert_eq!(syntax.stack_id(&names[..len]), len);
            for n in 1..=len {
                assert_eq!(syntax.stack_id(&names[..n]), n);
            }
        }
        assert_eq!(syntax.nodes.len(), names.len());
    }

    #[test]
    fn siblings_are_interned_by_content_across_the_lookup_boundary() {
        let mut syntax = VscodeSyntax::new();
        let names = [
            "aa", "bb", "cc", "dd", "ee", "ff", "gg", "hh", "ii", "jj", "kk", "ll",
        ];
        for name in names {
            syntax.push(0..1, &["root", name]);
        }
        for name in names.into_iter().rev() {
            let other = Box::leak(name.to_owned().into_boxed_str());
            syntax.push(1..2, &["root", other]);
        }
        assert_eq!(syntax.nodes.len(), 1 + names.len());
        assert_eq!(
            syntax.runs().map(|(_, path)| path[1]).collect::<Vec<_>>(),
            names
                .into_iter()
                .chain(names.into_iter().rev())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn only_leaf_paths_need_contiguous_storage() {
        let mut syntax = VscodeSyntax::new();
        for (i, scopes) in [
            &["a"][..],
            &["a", "b"],
            &["a", "b", "c"],
            &["a", "b", "d"],
            &["a", "e"],
        ]
        .into_iter()
        .enumerate()
        {
            syntax.push(i as u32..i as u32 + 1, scopes);
        }
        assert_eq!(syntax.runs().len(), 5);
        assert!(syntax.flat.get().is_none());
        let stacks = syntax.runs().map(|(_, s)| s).collect::<Vec<_>>();
        assert_eq!(stacks[0], &["a"]);
        assert_eq!(stacks[1], &["a", "b"]);
        assert_eq!(stacks[2], &["a", "b", "c"]);
        assert_eq!(stacks[3], &["a", "b", "d"]);
        assert_eq!(stacks[4], &["a", "e"]);
        assert_eq!(syntax.flat.get().unwrap().scopes.len(), 3 + 3 + 2);
    }

    #[test]
    fn styling_shared_prefixes_checks_parents_without_flattening() {
        use crate::{
            LanguageMetadata, Legend, Mode, PreparedTheme, Style, StylePatch, VscodeSelector,
        };

        let metadata = LanguageMetadata::new(
            "test",
            &[],
            Legend {
                token_types: &[],
                token_modifiers: &[],
            },
            &[Mode::Combined],
        );
        let inherited = StylePatch {
            italic: Some(true),
            ..StylePatch::default()
        };
        let direct = StylePatch {
            bold: Some(true),
            ..StylePatch::default()
        };
        let theme = PreparedTheme::new_vscode(
            &metadata,
            Style::default(),
            &[
                (VscodeSelector::parse("meta").unwrap(), inherited),
                (VscodeSelector::parse("meta > string").unwrap(), direct),
            ],
        );
        let mut syntax = VscodeSyntax::new();
        syntax.push(0..1, &["source", "meta", "string"]);
        syntax.push(1..2, &["source", "meta", "group", "string"]);

        let styles = syntax.styles(&theme);
        assert_eq!(styles[syntax.ranges[0].1], Some(inherited.overlay(direct)));
        assert_eq!(styles[syntax.ranges[1].1], Some(inherited));
        assert!(syntax.flat.get().is_none());
    }

    #[test]
    fn reading_then_extending_preserves_paths() {
        let mut syntax = VscodeSyntax::new();
        syntax.push(0..1, &["first"]);
        assert_eq!(syntax.runs().next().unwrap().1, &["first"]);
        syntax.push(1..2, &["second"]);
        assert_eq!(syntax.runs().last().unwrap().1, &["second"]);
    }

    #[test]
    fn deep_paths_keep_different_roots() {
        let mut builder = VscodeSyntaxBuilder::new();
        builder.push_layer(0..1, &["first"]);
        builder.push_layer(1..3, &["second"]);
        builder.push_layer(3..4, &["first"]);
        // Runs share a long suffix but have different outer layers.
        for _ in 0..128 {
            builder.push_layer(0..4, &["shared"]);
        }
        builder.push_layer(0..2, &["leaf"]);
        builder.push_layer(2..4, &["leaf"]);
        let syntax = builder.finish("abcd").unwrap();
        let roots: Vec<_> = syntax.runs().map(|(_, stack)| stack[0]).collect();
        assert_eq!(roots, ["first", "second", "second", "first"]);
        assert_eq!(
            syntax
                .ranges
                .iter()
                .map(|r| r.1)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            2
        );
    }

    #[test]
    fn large_tuple_vocabularies_keep_each_path() {
        static NAMES: [&str; 257] = ["scope"; 257];
        let source = "x".repeat(NAMES.len());
        let mut builder = VscodeSyntaxBuilder::new();
        for i in 0..NAMES.len() {
            builder.push_layer(i as u32..i as u32 + 1, &NAMES[..=i]);
        }
        let syntax = builder.finish(&source).unwrap();
        assert_eq!(syntax.runs().len(), NAMES.len());
        for (i, (_, stack)) in syntax.runs().enumerate() {
            assert_eq!(stack, &NAMES[..=i]);
        }
    }

    #[test]
    fn sparse_gaps_keep_exact_runs_and_line_breaks_at_utf8_boundaries() {
        let source = "é".repeat(1024) + "\r\nab\nç\r";
        let mut builder = VscodeSyntaxBuilder::new();
        builder.push_layer(0..source.len() as u32, &["root"]);
        builder.push_layer(12..2052, &["inner"]);
        builder.push_run(8..20, &["custom"]);
        builder.push_run(1024..1030, &["custom"]);
        let syntax = builder.finish(&source).unwrap();
        assert_eq!(
            syntax.runs().collect::<Vec<_>>(),
            [
                (0..8, &["root"][..]),
                (8..20, &["custom"][..]),
                (20..1024, &["root", "inner"][..]),
                (1024..1030, &["custom"][..]),
                (1030..2048, &["root", "inner"][..]),
                (2050..2052, &["root", "inner"][..]),
                (2053..2055, &["root"][..]),
            ]
        );
    }

    #[test]
    fn dense_and_sparse_boundaries_match_a_pointwise_scope_model() {
        for width in [256u32, 4096] {
            let mut source = "x".repeat(width as usize);
            source.replace_range(14..17, "\r\nx");
            let mut builder = VscodeSyntaxBuilder::new();
            static A: &[&str] = &["a", "repeat"];
            static B: &[&str] = &["b"];
            let mut model = Vec::new();
            for index in 0..200u32 {
                // Combine crossings, out-of-order starts and simultaneous changes.
                let range = (index * 17 % 61)..(97 + index * 13 % 71);
                let scopes = if index % 3 == 0 { A } else { B };
                builder.push_layer(range.clone(), scopes);
                model.push((range, scopes));
            }
            let syntax = builder.finish(&source).unwrap();
            let mut sample = syntax.runs().peekable();
            for offset in 0..width {
                if let Some((range, _)) = sample.peek()
                    && range.end == offset
                {
                    sample.next();
                }
                let actual = sample.peek().filter(|(r, _)| r.contains(&offset));
                if matches!(source.as_bytes()[offset as usize], b'\r' | b'\n') {
                    assert!(actual.is_none());
                } else {
                    let expected: Vec<_> = model
                        .iter()
                        .filter(|(range, _)| range.contains(&offset))
                        .flat_map(|(_, scopes)| scopes.iter().copied())
                        .collect();
                    assert_eq!(actual.unwrap().1, expected);
                }
            }
        }
    }

    #[test]
    fn identical_layer_boundaries_work_on_both_sides_of_inline_capacity() {
        // Two layers use four links in addition to one head per offset.
        for len in [27u32, 28] {
            let mut builder = VscodeSyntaxBuilder::new();
            builder.push_layer(0..len, &["root"]);
            builder.push_layer(0..len, &["nested"]);
            let syntax = builder.finish(&"x".repeat(len as usize)).unwrap();
            assert_eq!(
                syntax.runs().collect::<Vec<_>>(),
                [(0..len, &["root", "nested"][..])]
            );
        }
    }

    #[test]
    fn exact_runs_replace_covered_bytes_across_layer_boundaries() {
        let mut builder = VscodeSyntaxBuilder::new();
        builder.push_run(1..3, &["a"]);
        builder.push_layer(0..7, &["source.yaml"]);
        builder.push_run_in_context(3..5, 0, 1, || &["b"]);
        builder.push_layer(2..4, &["nested"]);
        let integrated = builder.finish("abcdefg").unwrap();
        assert_eq!(
            integrated.runs().collect::<Vec<_>>(),
            [
                (0..1, &["source.yaml"][..]),
                (1..3, &["a"][..]),
                (3..5, &["b"][..]),
                (5..7, &["source.yaml"][..]),
            ]
        );
    }

    #[test]
    fn indexed_layer_stacks_preserve_order_duplicates_and_string_pushes() {
        let mut builder = VscodeSyntaxBuilder::new();
        builder.push_layer(0..6, &["source"]);
        builder.push_layer(0..2, &["meta", "meta"]);
        builder.push_layer(1..4, &["leaf"]);
        builder.push_layer(4..6, &["meta", "meta"]);
        let mut syntax = builder.finish("ab\r\ncd").unwrap();
        syntax.push(6..7, &["source", "meta", "meta"]);
        assert_eq!(
            syntax.runs().collect::<Vec<_>>(),
            [
                (0..1, &["source", "meta", "meta"][..]),
                (1..2, &["source", "meta", "meta", "leaf"][..]),
                (4..6, &["source", "meta", "meta"][..]),
                (6..7, &["source", "meta", "meta"][..]),
            ]
        );
        assert_eq!(
            syntax
                .ranges
                .iter()
                .map(|r| r.1)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            2
        );
    }

    #[test]
    fn exact_runs_and_layers_share_interned_stacks() {
        let mut builder = VscodeSyntaxBuilder::new();
        builder.push_layer(0..3, &["root"]);
        builder.push_run_in_context(1..2, 0, 0, || &["root"]);
        let result = builder.finish("abc").unwrap();
        assert_eq!(result.nodes.len(), 1);
        assert_eq!(result.runs().len(), 3);
    }

    #[test]
    fn builder_reuses_parents_and_replaces_siblings_within_one_document() {
        let mut builder = VscodeSyntaxBuilder::new();
        builder.push_run_in_context(0..1, 0, 0, || &["parent"]);
        builder.push_run_in_context(1..2, 1, 1, || &["parent", "child"]);
        builder.push_run(2..3, &["separator"]);
        builder.push_run_in_context(3..4, 0, 0, || panic!("parent was rebuilt"));
        builder.push_run_in_context(4..5, 1, 2, || &["parent", "sibling"]);
        builder.push_run_in_context(5..6, 1, 2, || panic!("sibling was rebuilt"));
        assert_eq!(
            builder.finish("abcdef").unwrap().runs().collect::<Vec<_>>(),
            [
                (0..1, &["parent"][..]),
                (1..2, &["parent", "child"][..]),
                (2..3, &["separator"][..]),
                (3..4, &["parent"][..]),
                (4..5, &["parent", "sibling"][..]),
                (5..6, &["parent", "sibling"][..]),
            ]
        );

        let mut other = VscodeSyntaxBuilder::new();
        other.push_run_in_context(0..1, 0, 0, || &["new document"]);
        assert_eq!(
            other.finish("x").unwrap().runs().next(),
            Some((0..1, &["new document"][..]))
        );
    }

    #[test]
    fn builder_retains_deep_contexts_across_stack_table_growth() {
        let mut builder = VscodeSyntaxBuilder::new();
        let names = ["outer"; 96];
        let count = names.len() as u32;
        for index in 0..count {
            let depth = index as usize;
            builder.push_run_in_context(index..index + 1, depth, depth, || &names[..=depth]);
        }
        for index in count..2 * count {
            let depth = (2 * count - 1 - index) as usize;
            builder.push_run_in_context(index..index + 1, depth, depth, || {
                panic!("stack was rebuilt")
            });
        }
        let syntax = builder.finish(&"x".repeat(2 * names.len())).unwrap();
        assert_eq!(syntax.nodes.len(), names.len());
        for (index, (_, scopes)) in syntax.runs().enumerate() {
            assert_eq!(scopes, &names[..=index.min(2 * names.len() - 1 - index)]);
        }
    }

    #[test]
    fn sparse_depths_and_large_context_keys_do_not_alias_cached_runs() {
        let mut builder = VscodeSyntaxBuilder::new();
        builder.push_run_in_context(0..1, 0, u32::MAX as usize, || &["first"]);
        builder.push_run_in_context(1..2, usize::MAX, 0, || &["deep"]);
        if usize::BITS > 32 {
            builder.push_run_in_context(2..3, 0, usize::MAX, || &["large"]);
        }
        let at = if usize::BITS > 32 { 3 } else { 2 };
        builder.push_run_in_context(at..at + 1, 0, u32::MAX as usize, || &["first"]);
        let syntax = builder.finish(&"abcd"[..at as usize + 1]).unwrap();
        let names: Vec<_> = syntax.runs().map(|(_, scopes)| scopes[0]).collect();
        if usize::BITS > 32 {
            assert_eq!(names, ["first", "deep", "large", "first"]);
        } else {
            assert_eq!(names, ["first", "deep", "first"]);
        }
    }

    #[test]
    fn cached_runs_share_range_validation_with_explicit_runs() {
        let mut builder = VscodeSyntaxBuilder::new();
        builder.push_run_in_context(0..1, 0, 7, || &["name"]);
        builder.push_run(1..3, &["separator"]);
        builder.push_run_in_context(2..4, 0, 7, || panic!("context was rebuilt"));
        assert_eq!(
            builder.finish("abcd").unwrap_err(),
            InvalidOutput::VscodeRun(2)
        );
    }

    #[test]
    fn exact_runs_require_ordered_disjoint_utf8_ranges_and_nonempty_stacks() {
        let source = "éa\r\nxy";
        for (first, second, index) in [
            (1..2, None, 0),
            (0..0, None, 0),
            (0..4, None, 0),
            (4..5, None, 0),
            (5..8, None, 0),
            (0..3, Some(2..3), 1),
            (5..6, Some(0..2), 1),
        ] {
            let mut builder = VscodeSyntaxBuilder::new();
            builder.push_run(first, &["region"]);
            if let Some(second) = second {
                builder.push_run(second, &["region"]);
            }
            let result = builder.finish(source);
            assert_eq!(result.unwrap_err(), InvalidOutput::VscodeRun(index));
        }
        let mut builder = VscodeSyntaxBuilder::new();
        builder.push_run(0..2, &[]);
        let result = builder.finish(source);
        assert_eq!(result.unwrap_err(), InvalidOutput::VscodeRun(0));
    }
}
