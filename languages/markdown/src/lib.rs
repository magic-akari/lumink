//! Native Markdown highlighting over the SWC Markdown parser.
//!
//! Zed captures and VS Code scope stacks are projections of the same structure.
//! Markdown supplies no semantic tokens.

use lumink_core::{Language, LanguageMetadata, Legend, Mode, SyntaxMode, TokenStreams};

use parser::{Dialect, ParseOptions};
pub use swc_next_markdown_parser as parser;

mod vscode;
mod zed;

static METADATA: LanguageMetadata = LanguageMetadata::new(
    "markdown",
    zed::CAPTURE_NAMES,
    Legend {
        token_types: &[],
        token_modifiers: &[],
    },
    &[Mode::Combined, Mode::Standalone],
);

/// Source-backed Markdown syntax with Zed and native VS Code vocabularies.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Markdown;

impl Markdown {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// A source-size or syntax-output failure at the Lumink adapter boundary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MarkdownError {
    SourceTooLarge,
    Syntax(lumink_core::InvalidOutput),
}

impl std::fmt::Display for MarkdownError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SourceTooLarge => {
                formatter.write_str("Markdown source exceeds the supported 32-bit byte range")
            }
            Self::Syntax(error) => write!(formatter, "Markdown syntax output: {error}"),
        }
    }
}

impl std::error::Error for MarkdownError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Syntax(error) => Some(error),
            _ => None,
        }
    }
}

fn collect(source: &str, mode: Mode, syntax: SyntaxMode) -> Result<TokenStreams, MarkdownError> {
    u32::try_from(source.len()).map_err(|_| MarkdownError::SourceTooLarge)?;
    if mode == Mode::Standalone {
        return Ok(TokenStreams::Standalone {
            semantic: Vec::new(),
        });
    }
    let options = ParseOptions {
        dialect: Dialect::Extended,
        ..ParseOptions::default()
    };
    let document = parser::parse_with_options(source, options);
    let root = document.syntax();
    Ok(match syntax {
        SyntaxMode::Zed => TokenStreams::Combined {
            captures: zed::project(source, &root),
            semantic: Vec::new(),
        },
        SyntaxMode::Vscode => TokenStreams::Vscode {
            syntax: vscode::project(source, &root).map_err(MarkdownError::Syntax)?,
            semantic: Vec::new(),
        },
    })
}

impl Language for Markdown {
    type Error = MarkdownError;

    fn metadata(&self) -> &'static LanguageMetadata {
        &METADATA
    }

    fn collect_tokens(&mut self, source: &str, mode: Mode) -> Result<TokenStreams, Self::Error> {
        collect(source, mode, SyntaxMode::Zed)
    }

    fn collect_vscode_tokens(&mut self, source: &str) -> Option<Result<TokenStreams, Self::Error>> {
        Some(collect(source, Mode::Combined, SyntaxMode::Vscode))
    }
}
