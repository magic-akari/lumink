//! The contract implemented by each supported language.

use crate::{ColorPatch, Mode, SemanticToken, StylePatch, SyntaxMode, TokenStreams};

#[derive(Debug)]
pub struct Legend {
    pub token_types: &'static [&'static str],
    pub token_modifiers: &'static [&'static str],
}

/// A language-owned default over semantic type and modifier names.
/// Named styles use the first exact theme key present; `style` overlays it.
#[derive(Clone, Copy, Debug)]
pub struct SemanticFallback {
    /// Vocabulary used by the ordered style names.
    pub syntax: SyntaxMode,
    pub kind: Option<&'static str>,
    pub modifiers: &'static [&'static str],
    pub styles: &'static [&'static str],
    pub style: StylePatch,
}

impl SemanticFallback {
    pub const fn new(
        kind: Option<&'static str>,
        modifiers: &'static [&'static str],
        styles: &'static [&'static str],
    ) -> Self {
        Self {
            syntax: SyntaxMode::Zed,
            kind,
            modifiers,
            styles,
            style: StylePatch {
                foreground: ColorPatch::Inherit,
                background: ColorPatch::Inherit,
                bold: None,
                italic: None,
                underline: None,
                strikethrough: None,
            },
        }
    }

    /// An extension's ordered TextMate scope probes for a semantic type.
    pub const fn vscode(
        kind: &'static str,
        modifiers: &'static [&'static str],
        scopes: &'static [&'static str],
    ) -> Self {
        Self {
            syntax: SyntaxMode::Vscode,
            ..Self::new(Some(kind), modifiers, scopes)
        }
    }

    pub const fn with_style(mut self, style: StylePatch) -> Self {
        self.style = style;
        self
    }
}

/// Static metadata for one canonical language ID.
#[derive(Debug)]
pub struct LanguageMetadata {
    pub language: &'static str,
    pub capture_names: &'static [&'static str],
    pub legend: Legend,
    pub modes: &'static [Mode],
    /// Applied after shared semantic defaults and before explicit theme rules.
    pub semantic_fallbacks: &'static [SemanticFallback],
}

impl LanguageMetadata {
    /// Declare a language with no additional semantic defaults.
    pub const fn new(
        language: &'static str,
        capture_names: &'static [&'static str],
        legend: Legend,
        modes: &'static [Mode],
    ) -> Self {
        Self {
            language,
            capture_names,
            legend,
            modes,
            semantic_fallbacks: &[],
        }
    }

    pub const fn with_semantic_fallbacks(mut self, rules: &'static [SemanticFallback]) -> Self {
        self.semantic_fallbacks = rules;
        self
    }
}

pub trait Language {
    type Error;

    fn metadata(&self) -> &'static LanguageMetadata;

    /// Project tokens in absolute UTF-8 coordinates. The core accepts streams
    /// in any order and preserves the emission order of identical captures.
    /// Preserve the semantic type and modifier indices declared in the Legend.
    fn collect_tokens(&mut self, source: &str, mode: Mode) -> Result<TokenStreams, Self::Error>;

    /// Collect semantics independently of standalone coloring support.
    ///
    /// The default calls [`Self::collect_tokens`] once, choosing [`Mode::Standalone`]
    /// if it is listed in [`LanguageMetadata::modes`] and [`Mode::Combined`]
    /// otherwise. On success it keeps only the semantic stream. Override this
    /// method to skip syntax collection when the language has a semantic-only path.
    ///
    /// # Errors
    ///
    /// The default propagates the selected collector's error directly, including
    /// errors from syntax collection in combined mode.
    fn collect_semantic_tokens(&mut self, source: &str) -> Result<Vec<SemanticToken>, Self::Error> {
        let mode = if self.metadata().modes.contains(&Mode::Standalone) {
            Mode::Standalone
        } else {
            Mode::Combined
        };
        self.collect_tokens(source, mode)
            .map(TokenStreams::into_semantic_tokens)
    }

    /// Collect native TextMate scope stacks and the same semantic stream as
    /// combined Zed output. Return None when this syntax has no implementation.
    fn collect_vscode_tokens(
        &mut self,
        _source: &str,
    ) -> Option<Result<TokenStreams, Self::Error>> {
        None
    }
}

impl<L: Language + ?Sized> Language for &mut L {
    type Error = L::Error;

    fn metadata(&self) -> &'static LanguageMetadata {
        (**self).metadata()
    }

    fn collect_tokens(&mut self, source: &str, mode: Mode) -> Result<TokenStreams, Self::Error> {
        (**self).collect_tokens(source, mode)
    }

    fn collect_semantic_tokens(&mut self, source: &str) -> Result<Vec<SemanticToken>, Self::Error> {
        (**self).collect_semantic_tokens(source)
    }

    fn collect_vscode_tokens(&mut self, source: &str) -> Option<Result<TokenStreams, Self::Error>> {
        (**self).collect_vscode_tokens(source)
    }
}
