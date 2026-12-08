use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fmt::Write,
    fs,
    path::{Path, PathBuf},
};

pub struct Case {
    pub name: String,
    pub source: String,
    pub snapshot: String,
}

fn files(dir: &Path, recursive: bool) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).unwrap_or_else(|err| panic!("{}: {err}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_file() {
            paths.push(path);
        } else if recursive && path.is_dir() {
            paths.extend(files(&path, true));
        }
    }
    paths.sort();
    paths
}

pub enum Upstream {
    Pyrefly,
    TextMate,
    Zed,
}

pub fn cases(upstream: Upstream) -> Vec<Case> {
    let (producer, group, recursive, extension) = match upstream {
        Upstream::Pyrefly => ("pyrefly", "", false, "json"),
        Upstream::TextMate => ("textmate", "", true, "tsv"),
        Upstream::Zed => ("zed", "zed", false, "tsv"),
    };
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let inputs = tests.join("inputs").join(group);
    let snapshots = tests.join("snapshots").join(producer);
    let mut cases = Vec::new();
    let mut expected = Vec::new();
    for path in files(&inputs, recursive) {
        if !matches!(path.extension().and_then(OsStr::to_str), Some("py" | "pyi")) {
            continue;
        }
        let name = path
            .strip_prefix(&inputs)
            .unwrap()
            .to_str()
            .unwrap()
            .replace(std::path::MAIN_SEPARATOR, "/");
        let snapshot = snapshots.join(format!("{name}.{extension}"));
        cases.push(Case {
            name,
            source: fs::read_to_string(&path).unwrap(),
            snapshot: fs::read_to_string(&snapshot).unwrap_or_else(|err| {
                panic!(
                    "{}: {err}. Run node tests/reference/python/snapshots.cjs {producer}",
                    snapshot.display()
                )
            }),
        });
        expected.push(snapshot);
    }
    assert!(
        !cases.is_empty(),
        "no Python inputs in {}",
        inputs.display()
    );
    expected.sort();
    let actual: Vec<_> = files(&snapshots, true)
        .into_iter()
        .filter(|path| path.extension() == Some(OsStr::new(extension)))
        .collect();
    assert_eq!(actual, expected, "stale {producer} snapshots");
    cases
}

pub fn source_hash(source: &str) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(source.as_bytes()) {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

pub fn difference_settings() -> insta::Settings {
    let mut settings = insta::Settings::clone_current();
    settings.set_snapshot_path("../snapshots/lumink");
    settings.set_prepend_module_to_snapshot(false);
    settings.set_omit_expression(true);
    settings
}
