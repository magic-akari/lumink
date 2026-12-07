//! Portable theme bytes. Names borrow the input until the theme is prepared.
use std::collections::BTreeMap;
use std::fmt;

use crate::{LanguageMetadata, PreparedTheme, Style, StylePatch, SyntaxMode};

mod bytes;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeError(&'static str);

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for ThemeError {}

const fn identifier(name: &str) -> bool {
    let mut i = 0;
    while i < name.len() {
        let byte = name.as_bytes()[i];
        if !byte.is_ascii_alphanumeric() && !matches!(byte, b'_' | b'-' | b'+') {
            return false;
        }
        i += 1;
    }
    !name.is_empty()
}

const fn split_once(text: &str, separator: u8) -> (&str, Option<&str>) {
    let mut i = 0;
    while i < text.len() {
        if text.as_bytes()[i] == separator {
            let (head, tail) = text.split_at(i);
            return (head, Some(tail.split_at(1).1));
        }
        i += 1;
    }
    (text, None)
}

const fn split_language(selector: &str) -> (&str, Option<&str>) {
    split_once(selector, b':')
}

const fn dotted_identifier(mut text: &str) -> bool {
    loop {
        let (part, rest) = split_once(text, b'.');
        if !identifier(part) {
            return false;
        }
        match rest {
            Some(rest) => text = rest,
            None => return true,
        }
    }
}

const fn equal(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut i = 0;
    while i < left.len() {
        if left.as_bytes()[i] != right.as_bytes()[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Validate a dotted capture name with an optional exact language ID.
pub const fn validate_syntax_selector(selector: &str) -> Result<(), ThemeError> {
    let (name, language) = split_language(selector);
    let language_valid = match language {
        Some(language) => identifier(language),
        None => true,
    };
    if dotted_identifier(name) && language_valid {
        Ok(())
    } else {
        Err(ThemeError("invalid syntax capture name or language"))
    }
}

/// A list of literal TextMate scope paths separated by commas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VscodeSelector<'a>(&'a str);

impl<'a> VscodeSelector<'a> {
    pub fn parse(text: &'a str) -> Result<Self, ThemeError> {
        for path in text.split(',') {
            let mut allow_child = false;
            for name in path.trim().split(' ') {
                if name == ">" && allow_child {
                    allow_child = false;
                } else if name.split('.').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_graphic() && !matches!(b, b',' | b'>'))
                }) {
                    allow_child = true;
                } else {
                    return Err(ThemeError("invalid TextMate scope selector"));
                }
            }
            if !allow_child {
                return Err(ThemeError("missing TextMate scope after child combinator"));
            }
        }
        Ok(Self(text))
    }

    pub fn as_str(self) -> &'a str {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selector<'a>(&'a str);

impl<'a> Selector<'a> {
    pub const fn parse(text: &'a str) -> Result<Self, ThemeError> {
        let (token, language) = split_language(text);
        let (kind, mut modifiers) = split_once(token, b'.');
        let language_valid = match language {
            Some(language) => identifier(language),
            None => true,
        };
        if (!equal(kind, "*") && !identifier(kind)) || !language_valid {
            return Err(ThemeError("invalid semantic token type or language"));
        }
        // TokenStreams uses a 32-bit modifier set.
        let mut seen = [""; 32];
        let mut count = 0;
        while let Some(rest) = modifiers {
            let (name, remaining) = split_once(rest, b'.');
            if count == seen.len() || !identifier(name) {
                return Err(ThemeError("invalid, repeated or excess semantic modifier"));
            }
            let mut i = 0;
            while i < count {
                if equal(seen[i], name) {
                    return Err(ThemeError("invalid, repeated or excess semantic modifier"));
                }
                i += 1;
            }
            seen[count] = name;
            count += 1;
            modifiers = remaining;
        }
        Ok(Self(text))
    }

    pub fn as_str(self) -> &'a str {
        self.0
    }

    fn parts(
        self,
    ) -> (
        Option<&'a str>,
        impl Iterator<Item = &'a str>,
        Option<&'a str>,
    ) {
        let (token, language) = split_language(self.0);
        let mut parts = token.split('.');
        let kind = parts.next().filter(|&kind| kind != "*");
        (kind, parts, language)
    }
}

/// One theme variant, portable across language legends.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Theme<'a> {
    pub document_style: StylePatch,
    /// Zed capture names. Must be empty for a VS Code theme.
    pub styles: BTreeMap<&'a str, StylePatch>,
    /// Ordered TextMate selectors. An empty list still selects VS Code syntax.
    pub vscode_syntax: Option<Vec<(VscodeSelector<'a>, StylePatch)>>,
    pub semantic_rules: Vec<(Selector<'a>, StylePatch)>,
}

impl<'a> Theme<'a> {
    /// Select the matching syntax stream before tokenizing a document.
    pub fn syntax_mode(&self) -> SyntaxMode {
        if self.vscode_syntax.is_some() {
            SyntaxMode::Vscode
        } else {
            SyntaxMode::Zed
        }
    }

    /// Resolve the document's default style.
    pub fn base_style(&self) -> Style {
        self.document_style
            .apply(Style::default(), Style::default())
    }

    pub fn prepare<'m>(&self, metadata: &'m LanguageMetadata) -> PreparedTheme<'m> {
        let base = self.base_style();
        let mut theme = match &self.vscode_syntax {
            Some(rules) => PreparedTheme::new_vscode(metadata, base, rules),
            None => PreparedTheme::new(metadata, base, |key| self.styles.get(key).copied()),
        };
        for &(selector, style) in &self.semantic_rules {
            let (kind, modifiers, language) = selector.parts();
            theme.add_rule(kind, modifiers, language, style);
        }
        theme.finish()
    }
}
