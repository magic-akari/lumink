//! Compile Lumink theme sources into portable theme bytes.

#[cfg(feature = "source")]
mod source;
#[cfg(feature = "source")]
pub use source::{Error, Result, ThemeSource};
