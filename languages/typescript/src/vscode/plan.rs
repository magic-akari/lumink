//! Adapt the shared scope assembler to native SWC spans.

use crate::input::{Profile, SourceMap};
use lumink_core::{InvalidOutput, VscodeSyntax, VscodeSyntaxBuilder};
use swc_next_ecma_ast::Span;

pub(super) type Scopes = &'static ScopeSet;

pub(super) struct ScopeSet {
    pub(super) typescript: &'static [&'static str],
    pub(super) tsx: &'static [&'static str],
    pub(super) javascript: &'static [&'static str],
    pub(super) jsx: &'static [&'static str],
    pub(super) jsonc: &'static [&'static str],
}

impl ScopeSet {
    fn select(&self, profile: Profile) -> &'static [&'static str] {
        match profile {
            Profile::TypeScript | Profile::Json => self.typescript,
            Profile::JavaScript => self.javascript,
            Profile::Tsx => self.tsx,
            Profile::Jsx => self.jsx,
            Profile::Jsonc => self.jsonc,
        }
    }
}

pub(super) struct Plan {
    builder: VscodeSyntaxBuilder,
    profile: Profile,
    map: SourceMap,
}

impl Plan {
    pub(super) fn new(profile: Profile, map: SourceMap) -> Self {
        Self {
            builder: VscodeSyntaxBuilder::new(),
            profile,
            map,
        }
    }

    pub(super) fn add(&mut self, span: Span, scopes: Scopes) {
        if let Some(range) = self.map.range(span) {
            self.builder.push_layer(range, scopes.select(self.profile));
        }
    }

    pub(super) fn finish(self, source: &str) -> Result<VscodeSyntax, InvalidOutput> {
        self.builder.finish(self.map.source(source))
    }
}

const fn ends_with(name: &str, suffix: &str) -> bool {
    let name = name.as_bytes();
    let suffix = suffix.as_bytes();
    if suffix.len() > name.len() {
        return false;
    }
    let mut index = 0;
    while index < suffix.len() {
        if name[name.len() - suffix.len() + index] != suffix[index] {
            return false;
        }
        index += 1;
    }
    true
}

pub(super) const fn renamed_len(name: &str, old: &str, new: &str) -> usize {
    if ends_with(name, old) {
        name.len() - old.len() + new.len()
    } else {
        name.len()
    }
}

pub(super) const fn rename<const N: usize>(name: &str, old: &str, new: &str) -> [u8; N] {
    let replace = ends_with(name, old);
    let prefix = if replace {
        name.len() - old.len()
    } else {
        name.len()
    };
    let mut output = [0; N];
    let mut index = 0;
    while index < prefix {
        output[index] = name.as_bytes()[index];
        index += 1;
    }
    if replace {
        let mut next = 0;
        while next < new.len() {
            output[index] = new.as_bytes()[next];
            index += 1;
            next += 1;
        }
    }
    output
}
