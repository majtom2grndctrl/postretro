// Grep gate: the reflection-probe tile size is a stage input. Production compiler source names the
// engine default only where the default is defined, and production runtime source never names it:
// the runtime reads every size from section 54's header.
// See: context/lib/resource_management.md §5 · build_pipeline.md §Compiler pipeline step 14

use std::fs;
use std::path::{Path, PathBuf};

fn crates_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .to_path_buf()
}

/// Every `.rs` file under `dir`, recursively.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Whether `path` is test code: a test file by name or under a `tests` directory.
fn is_test_file(path: &Path) -> bool {
    let name = path.file_name().unwrap().to_string_lossy();
    name.ends_with("_tests.rs")
        || name.ends_with("_test.rs")
        || name == "tests.rs"
        || name.contains("test_fixtures")
        || name.contains("test_support")
        || path.components().any(|c| c.as_os_str() == "tests")
}

/// `source` without an inline `#[cfg(test)] mod tests { … }` tail.
fn production_text(source: &str) -> &str {
    match source.find("#[cfg(test)]\nmod tests {") {
        Some(at) => &source[..at],
        None => source,
    }
}

/// Whether `text` names `name` as a whole identifier.
fn names(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].chars().next();
        let ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        !ident(before) && !ident(after)
    })
}

/// Production files under `src` (relative to `crates/`) naming any of `constants`,
/// as `path: name`.
fn offenders(src: &Path, constants: &[&str], allowed: &[&str]) -> Vec<String> {
    let mut files = Vec::new();
    rust_files(src, &mut files);
    let mut found = Vec::new();
    for file in files {
        if is_test_file(&file) {
            continue;
        }
        let relative = file
            .strip_prefix(crates_root())
            .unwrap()
            .to_string_lossy()
            // `/` on every host: the allowed paths are written with it.
            .replace('\\', "/");
        if allowed.iter().any(|allowed| relative == *allowed) {
            continue;
        }
        let source = fs::read_to_string(&file).unwrap();
        for constant in constants {
            if names(production_text(&source), constant) {
                found.push(format!("{relative}: {constant}"));
            }
        }
    }
    found
}

#[test]
fn no_production_compiler_source_reads_the_tile_constants_outside_the_default() {
    let found = offenders(
        &crates_root().join("level-compiler/src"),
        &[
            "REFLECTION_PROBE_TILE_DIMENSION",
            "TILE_INTERIOR",
            "CAPTURE_MIP0_TEXEL_ANGLE",
        ],
        &["level-compiler/src/reflection_probes/tile.rs"],
    );
    assert!(
        found.is_empty(),
        "tile constants read in production: {found:#?}"
    );
    // The gate sees the one place the default is defined.
    let tile =
        fs::read_to_string(crates_root().join("level-compiler/src/reflection_probes/tile.rs"))
            .unwrap();
    assert!(names(&tile, "REFLECTION_PROBE_TILE_DIMENSION"));
}

#[test]
fn no_production_runtime_source_reads_the_tile_constant() {
    let mut found = Vec::new();
    for entry in fs::read_dir(crates_root()).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        // The compiler is gated above, level-format defines the default, and
        // the authoring tools never read a section's tiles.
        if [
            "level-compiler",
            "level-format",
            "tool",
            "xtask",
            "script-compiler",
        ]
        .contains(&name.as_str())
            || !path.join("src").is_dir()
        {
            continue;
        }
        found.extend(offenders(
            &path.join("src"),
            &["REFLECTION_PROBE_TILE_DIMENSION"],
            &[],
        ));
    }
    assert!(
        found.is_empty(),
        "the runtime reads the tile constant: {found:#?}"
    );
}
