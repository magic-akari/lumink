//! Compile Lumink theme sources into portable theme bytes.

pub mod constant;

#[cfg(feature = "source")]
mod source;
#[cfg(feature = "source")]
pub use source::{Error, Result, ThemeSource};
