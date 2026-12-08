#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SymbolId(u32);

impl SymbolId {
    pub(crate) fn from_index(index: usize) -> Self {
        Self(u32::try_from(index).expect("TypeScript analysis symbol arena exceeds u32"))
    }

    #[must_use]
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    #[must_use]
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }
}

impl From<swc_next_ecma_ast::Span> for Span {
    fn from(span: swc_next_ecma_ast::Span) -> Self {
        Self::new(span.start, span.end)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SymbolKind {
    Namespace,
    Class,
    Enum,
    Interface,
    TypeParameter,
    TypeAlias,
    Parameter,
    Variable,
    Property,
    EnumMember,
    Function,
    Method,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SymbolModifiers(u16);

impl SymbolModifiers {
    pub const READONLY: Self = Self(1 << 0);
    pub const STATIC: Self = Self(1 << 1);
    pub const ASYNC: Self = Self(1 << 3);
    pub const LOCAL: Self = Self(1 << 4);
    pub const DEFAULT_LIBRARY: Self = Self(1 << 5);

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }
}

impl std::ops::BitOr for SymbolModifiers {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for SymbolModifiers {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

#[cfg(test)]
#[derive(Clone, Debug)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub modifiers: SymbolModifiers,
    pub definition: Span,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OccurrenceRole {
    Declaration,
    Reference,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OccurrenceContext {
    Value,
    Type,
    Namespace,
    Member,
    /// A destructuring key, distinct from a receiver's member access.
    Pattern,
    Syntax,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OccurrenceProvenance {
    /// A lexical symbol/reference relationship proven by the lexical binder.
    Binding,
    /// A value reference to the global `undefined` with no shadowing binding.
    BuiltinUndefined,
    /// A kind or member relationship proven by Lumink's highlighting-only shape analysis.
    TypeShape,
    /// A role proven directly by the parsed grammar, without symbol identity.
    Syntax,
    /// A name whose semantic target could not be resolved, including external imports.
    Unresolved,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Occurrence {
    pub span: Span,
    pub symbol: Option<SymbolId>,
    pub kind: SymbolKind,
    pub role: OccurrenceRole,
    pub context: OccurrenceContext,
    pub provenance: OccurrenceProvenance,
    pub modifiers: SymbolModifiers,
}

#[cfg(test)]
#[derive(Clone, Debug)]
pub struct SemanticModel {
    pub(crate) symbols: Vec<Symbol>,
    /// Unique facts ordered by `(span.start, span.end)` by the analyzer.
    pub(crate) occurrences: Vec<Occurrence>,
}

#[cfg(test)]
impl SemanticModel {
    #[must_use]
    pub fn symbols(&self) -> &[Symbol] {
        &self.symbols
    }

    #[must_use]
    pub fn occurrences(&self) -> &[Occurrence] {
        &self.occurrences
    }

    #[must_use]
    pub fn symbol(&self, id: SymbolId) -> &Symbol {
        &self.symbols[id.index()]
    }

    #[must_use]
    pub fn occurrence_at(&self, start: u32, end: u32) -> Option<&Occurrence> {
        let index = self
            .occurrences
            .binary_search_by_key(&(start, end), |occurrence| {
                (occurrence.span.start, occurrence.span.end)
            })
            .ok()?;
        self.occurrences.get(index)
    }
}
