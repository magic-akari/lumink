//! Highlight source code with your choice of language and theme.
//!
//! With the default features, you can render a Go snippet in a terminal:
//!
//! ```
//! # #[cfg(all(feature = "go", feature = "builtin_themes"))]
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use lumink::{Highlighter, Mode, Theme, go::Go, render_ansi, themes};
//!
//! let theme = Theme::from_bytes(themes::github_dark())?;
//! let mut highlighter = Highlighter::new(Go, &theme, Mode::Combined)?;
//! let document = highlighter.highlight("package main\n")?;
//! print!("{}", render_ansi(document.styled()));
//! # Ok(())
//! # }
//! # #[cfg(not(all(feature = "go", feature = "builtin_themes")))]
//! # fn main() {}
//! ```

pub use lumink_core::*;

#[cfg(feature = "go")]
pub use lumink_language_go as go;
#[cfg(feature = "graphql")]
pub use lumink_language_graphql as graphql;
#[cfg(feature = "lua")]
pub use lumink_language_lua as lua;
#[cfg(feature = "markdown")]
pub use lumink_language_markdown as markdown;
#[cfg(feature = "php")]
pub use lumink_language_php as php;
#[cfg(feature = "python")]
pub use lumink_language_python as python;
#[cfg(feature = "rust")]
pub use lumink_language_rust as rust;
#[cfg(feature = "toml")]
pub use lumink_language_toml as toml;
#[cfg(feature = "typescript")]
pub use lumink_language_typescript as typescript;
#[cfg(feature = "yaml")]
pub use lumink_language_yaml as yaml;

#[cfg(feature = "builtin_themes")]
pub use lumink_themes as themes;
