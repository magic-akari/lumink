//! Built-in themes as portable `.lumink` bytes.

#[cfg(feature = "catalog")]
mod catalog;

#[cfg(feature = "catalog")]
pub use catalog::ThemeEntry;

macro_rules! theme {
    ($($name:ident => $source:literal,)+) => {
        $(
            #[doc = concat!("Get the portable bytes for the `", stringify!($name), "` theme.")]
            pub const fn $name() -> &'static [u8] {
                use lumink_theme_compiler::constant;
                const SOURCE: &str = include_str!($source);
                const LAYOUT: constant::Layout = constant::layout(SOURCE);
                const BYTES: [u8; LAYOUT.bytes] = constant::compile::<
                    { LAYOUT.bytes },
                    { LAYOUT.entries },
                    { LAYOUT.text },
                >(SOURCE);
                &BYTES
            }
        )+

        #[cfg(feature = "catalog")]
        /// The built-in themes available for selection.
        pub static THEMES: &[ThemeEntry] = &[
            $({
                use lumink_theme_compiler::constant;
                const SOURCE: &str = include_str!($source);
                const NAME: [u8; { constant::layout(SOURCE).name }] =
                    constant::display_name(SOURCE);
                const LABEL: &str = match str::from_utf8(&NAME) {
                    Ok(label) => label,
                    Err(_) => panic!("theme name must be UTF-8"),
                };
                ThemeEntry::new($source, LABEL, $name)
            },)+
        ];

        #[cfg(test)]
        mod tests {
            use std::{collections::BTreeSet, fs, path::Path};

            use lumink_core::Theme;
            use lumink_theme_compiler::ThemeSource;

            $(
                #[test]
                fn $name() {
                    const BYTES: &[u8] = super::$name();
                    let source = ThemeSource::from_json(include_bytes!($source)).unwrap();
                    assert_eq!(BYTES, source.compile().unwrap());
                    Theme::from_bytes(BYTES).unwrap();
                }
            )+

            #[test]
            fn every_source_has_a_checked_export() {
                let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
                let mut actual = BTreeSet::new();
                for family in fs::read_dir(&root).unwrap() {
                    let path = family.unwrap().path();
                    if !path.is_dir() {
                        continue;
                    }
                    for entry in fs::read_dir(path).unwrap() {
                        let path = entry.unwrap().path();
                        if path.extension().is_some_and(|ext| ext == "json") {
                            actual.insert(path);
                        }
                    }
                }
                let expected = BTreeSet::from([$(root.join($source),)+]);
                assert_eq!(actual, expected);
            }
        }
    };
}

theme! {
    github_dark => "github/github-dark.json",
    github_light => "github/github-light.json",
}
