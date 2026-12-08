//! Select native queries, then project their owned results outside the database.

use lumink_core::{SyntaxMode, TokenStreams};
use ra_ap_ide::{Analysis, HlRange};
use ra_ap_syntax::ast;
use triomphe::Arc;

use crate::{RustError, semantic, syntax, vscode};

pub(super) enum Request {
    Semantic,
    Combined(SyntaxMode),
}

enum SyntaxInput {
    None,
    Zed(ast::SourceFile),
    Vscode(ast::SourceFile),
}

struct Native {
    highlights: Vec<HlRange>,
    syntax: SyntaxInput,
}

pub(super) fn tokens(source: &str, request: Request) -> Result<TokenStreams, RustError> {
    let Native { highlights, syntax } = analyze(source, request)?;
    let semantic = semantic::collect(source, highlights);
    Ok(match syntax {
        SyntaxInput::None => TokenStreams::Standalone { semantic },
        SyntaxInput::Zed(parsed) => TokenStreams::Combined {
            captures: syntax::collect(&parsed),
            semantic,
        },
        SyntaxInput::Vscode(parsed) => TokenStreams::Vscode {
            syntax: vscode::collect(source, parsed).map_err(RustError::Syntax)?,
            semantic,
        },
    })
}

fn analyze(source: &str, request: Request) -> Result<Native, RustError> {
    u32::try_from(source.len()).map_err(|_| RustError::SourceTooLarge)?;
    let virtual_root = if cfg!(windows) { "C:\\" } else { "/" };
    let root = virtual_root
        .try_into()
        .map_err(|_| RustError::InvalidVirtualRoot)?;
    let (analysis, file) = Analysis::from_single_file(source.to_owned(), Arc::new(root));
    let highlights = analysis
        .highlight(semantic::highlight_config(), file)
        .map_err(|_| RustError::AnalysisCancelled)?;
    let syntax = match request {
        Request::Semantic => SyntaxInput::None,
        Request::Combined(mode) => {
            // This retrieves the native database's cached parse. Keep its CST
            // for local syntax collection without retaining HIR/query caches.
            let parsed = analysis
                .parse(file)
                .map_err(|_| RustError::AnalysisCancelled)?;
            match mode {
                SyntaxMode::Zed => SyntaxInput::Zed(parsed),
                SyntaxMode::Vscode => SyntaxInput::Vscode(parsed),
            }
        }
    };
    Ok(Native { highlights, syntax })
}
