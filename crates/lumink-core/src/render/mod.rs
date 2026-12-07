//! Serialize one composition for different display targets.

use crate::{Style, StyledSpan};

mod ansi;
mod html;

pub use ansi::render_ansi;
pub use html::render_html;

/// A composition tied to its source. Construct it with
/// [`PreparedTheme::compose_document`](crate::PreparedTheme::compose_document).
#[derive(Debug)]
pub struct StyledDocument<'source> {
    pub(crate) source: &'source str,
    pub(crate) base: Style,
    pub(crate) spans: Vec<StyledSpan>,
}

impl StyledDocument<'_> {
    pub fn spans(&self) -> &[StyledSpan] {
        &self.spans
    }

    fn segments(&self) -> impl Iterator<Item = (&str, Style)> {
        self.spans
            .iter()
            .map(|span| (&self.source[span.range.clone()], span.style))
    }
}
