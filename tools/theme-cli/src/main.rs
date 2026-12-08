use std::{
    env, fs,
    io::{self, Write},
};

use lumink_theme_compiler::{Result, ThemeSource};

const HELP: &str = "Usage: lumink-theme-cli compile INPUT.json

Compile a theme JSON file and write portable .lumink bytes to stdout.
";

fn main() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    match args.as_slice() {
        [command, path] if command == "compile" => {
            let bytes = ThemeSource::from_json(&fs::read(path)?)?.compile()?;
            io::stdout().lock().write_all(&bytes)?;
            Ok(())
        }
        [flag] if flag == "-h" || flag == "--help" => {
            io::stdout().lock().write_all(HELP.as_bytes())?;
            Ok(())
        }
        _ => Err("usage: lumink-theme-cli compile INPUT.json".into()),
    }
}
