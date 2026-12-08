use swc_next_ecma_ast::SymbolId;

/// Facts indexed by the lexical binder's stable, contiguous symbol arena.
/// Each table belongs to one semantic analysis and covers its entire arena.
pub(super) struct SymbolTable<T> {
    entries: Vec<Option<T>>,
}

impl<T> SymbolTable<T> {
    pub(super) fn new(symbol_count: usize) -> Self {
        Self {
            entries: std::iter::repeat_with(|| None).take(symbol_count).collect(),
        }
    }

    pub(super) fn get(&self, symbol: SymbolId) -> Option<&T> {
        self.entries[symbol.index()].as_ref()
    }

    pub(super) fn get_or_insert_default(&mut self, symbol: SymbolId) -> &mut T
    where
        T: Default,
    {
        self.entries[symbol.index()].get_or_insert_default()
    }

    pub(super) fn insert(&mut self, symbol: SymbolId, value: T) {
        self.entries[symbol.index()] = Some(value);
    }
}
