//! A small terminal viewer assembled entirely from Lumink's public APIs.

use std::{
    borrow::Cow,
    env,
    error::Error,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use lumink::go::Go;
use lumink::graphql::Graphql;
use lumink::lua::Lua;
use lumink::markdown::Markdown;
use lumink::php::Php;
use lumink::python::Python;
use lumink::rust::Rust;
use lumink::toml::Toml;
use lumink::typescript::{JavaScript, Json, Jsonc, Jsx, Tsx, TypeScript};
use lumink::yaml::Yaml;
use lumink::{EmbeddedHighlighter, Highlighter, Language, Mode, Theme, render_ansi};

use lumink_themes::THEMES;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const HELP: &str = "Usage: lumink-preview [OPTIONS] FILE

Highlight one UTF-8 source file as truecolor ANSI on stdout.

Options:
  -l, --language LANGUAGE   Override file extension detection
  -t, --theme ID_OR_FILE   Built-in ID or compiled .lumink file (default: github-dark-default)
      --list-themes       List built-in theme IDs and display names
  -h, --help              Show this help

";

struct SourceLanguage {
    id: &'static str,
    extensions: &'static [&'static str],
    highlight: fn(&str, &Theme<'_>) -> Result<String>,
}

const LANGUAGES: &[SourceLanguage] = &[
    SourceLanguage {
        id: "go",
        extensions: &["go"],
        highlight: |source, theme| highlight(Go, source, theme),
    },
    SourceLanguage {
        id: "graphql",
        extensions: &["graphql", "gql", "graphqls"],
        highlight: |source, theme| highlight(Graphql, source, theme),
    },
    SourceLanguage {
        id: "lua",
        extensions: &["lua"],
        highlight: |source, theme| highlight(Lua::default(), source, theme),
    },
    SourceLanguage {
        id: "markdown",
        extensions: &["md", "markdown", "mdown", "mkd"],
        highlight: highlight_markdown,
    },
    SourceLanguage {
        id: "php",
        extensions: &["php", "phtml", "phpt"],
        highlight: |source, theme| highlight(Php, source, theme),
    },
    SourceLanguage {
        id: "python",
        extensions: &["py", "pyi"],
        highlight: |source, theme| highlight(Python, source, theme),
    },
    SourceLanguage {
        id: "rust",
        extensions: &["rs"],
        highlight: |source, theme| highlight(Rust, source, theme),
    },
    SourceLanguage {
        id: "toml",
        extensions: &["toml"],
        highlight: |source, theme| highlight(Toml, source, theme),
    },
    SourceLanguage {
        id: "yaml",
        extensions: &["yaml", "yml"],
        highlight: |source, theme| highlight(Yaml, source, theme),
    },
    SourceLanguage {
        id: "typescript",
        extensions: &["ts", "mts", "cts"],
        highlight: |source, theme| highlight(TypeScript::default(), source, theme),
    },
    SourceLanguage {
        id: "typescriptreact",
        extensions: &["tsx"],
        highlight: |source, theme| highlight(Tsx::default(), source, theme),
    },
    SourceLanguage {
        id: "javascript",
        extensions: &["js", "mjs", "cjs"],
        highlight: |source, theme| highlight(JavaScript::default(), source, theme),
    },
    SourceLanguage {
        id: "javascriptreact",
        extensions: &["jsx"],
        highlight: |source, theme| highlight(Jsx::default(), source, theme),
    },
    SourceLanguage {
        id: "json",
        extensions: &["json"],
        highlight: |source, theme| highlight(Json::default(), source, theme),
    },
    SourceLanguage {
        id: "jsonc",
        extensions: &["jsonc"],
        highlight: |source, theme| highlight(Jsonc::default(), source, theme),
    },
];

impl SourceLanguage {
    fn named(name: &OsStr) -> Result<&'static Self> {
        LANGUAGES
            .iter()
            .find(|language| name == language.id)
            .ok_or_else(|| {
                format!("unknown language {name:?}; see --help for supported language IDs").into()
            })
    }

    fn for_path(path: &Path) -> Result<&'static Self> {
        let extension = path.extension().and_then(OsStr::to_str);
        LANGUAGES
            .iter()
            .find(|language| extension.is_some_and(|ext| language.extensions.contains(&ext)))
            .ok_or_else(|| {
                format!(
                    "cannot infer language for {}; use --language",
                    path.display()
                )
                .into()
            })
    }
}

fn highlight<L: Language>(language: L, source: &str, theme: &Theme<'_>) -> Result<String>
where
    L::Error: Error + 'static,
{
    let highlighted = Highlighter::new(language, theme, Mode::Combined)?.highlight(source)?;
    Ok(render_ansi(highlighted.styled()))
}

fn highlight_markdown(source: &str, theme: &Theme<'_>) -> Result<String> {
    let root = Highlighter::new(Markdown, theme, Mode::Combined)?;
    let mut highlighter = EmbeddedHighlighter::new(root);
    highlighter.register(Highlighter::new(Yaml, theme, Mode::Combined)?)?;
    highlighter.register(Highlighter::new(
        TypeScript::default(),
        theme,
        Mode::Combined,
    )?)?;
    Ok(render_ansi(highlighter.highlight(source)?.styled()))
}

fn print_help(output: &mut impl Write) -> io::Result<()> {
    output.write_all(HELP.as_bytes())?;
    let languages = LANGUAGES
        .iter()
        .map(|language| language.id)
        .collect::<Vec<_>>();
    writeln!(output, "Languages: {}", languages.join(", "))
}

fn theme_bytes(name: &OsStr) -> Result<Cow<'static, [u8]>> {
    if let Some(bytes) = name
        .to_str()
        .and_then(|id| THEMES.iter().find(|theme| theme.id() == id))
    {
        return Ok(Cow::Borrowed(bytes.bytes()));
    }
    let path = Path::new(name);
    fs::read(path).map(Cow::Owned).map_err(|error| {
        format!(
            "cannot load theme {}: {error}; use --list-themes for built-in IDs",
            path.display()
        )
        .into()
    })
}

fn run() -> Result<()> {
    let mut args = env::args_os().skip(1).peekable();
    let mut output = io::stdout().lock();
    if args.peek().is_none() {
        return Ok(print_help(&mut output)?);
    }
    let mut file = None;
    let mut language = None;
    let mut theme = OsString::from("github-dark-default");
    while let Some(argument) = args.next() {
        match argument.to_str() {
            Some("-h" | "--help") => {
                return Ok(print_help(&mut output)?);
            }
            Some("--list-themes") => {
                let mut themes = THEMES.iter().collect::<Vec<_>>();
                themes.sort_by_key(|theme| theme.id());
                for theme in themes {
                    writeln!(output, "{}\t{}", theme.id(), theme.name)?;
                }
                return Ok(());
            }
            Some("-l" | "--language") => {
                language = Some(SourceLanguage::named(
                    &args.next().ok_or("--language needs a language ID")?,
                )?);
            }
            Some("-t" | "--theme") => {
                theme = args.next().ok_or("--theme needs a theme ID or file")?
            }
            Some("--") => {
                for path in args.by_ref() {
                    if file.replace(PathBuf::from(path)).is_some() {
                        return Err("expected one source file".into());
                    }
                }
            }
            Some(value) if value.starts_with('-') => {
                return Err(format!("unknown option {value}; use --help").into());
            }
            _ => {
                if file.replace(PathBuf::from(argument)).is_some() {
                    return Err("expected one source file".into());
                }
            }
        }
    }
    let file = file.ok_or("expected a source file; use --help")?;
    let language = match language {
        Some(language) => language,
        None => SourceLanguage::for_path(&file)?,
    };
    let source =
        fs::read_to_string(&file).map_err(|error| format!("{}: {error}", file.display()))?;
    let bytes = theme_bytes(&theme)?;
    let theme = Theme::from_bytes(&bytes)?;
    output.write_all((language.highlight)(&source, &theme)?.as_bytes())?;
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::BrokenPipe) =>
        {
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("lumink-preview: {error}");
            ExitCode::FAILURE
        }
    }
}
