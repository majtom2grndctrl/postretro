//! Finds a workspace binary the outer Cargo build already produced, so a test
//! that runs it needs no nested Cargo build. Dev-dependency only.
//! See: `context/lib/testing_guide.md`

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

/// The binary `name` from the running test's own target directory, if it is up
/// to date with this checkout. `None` on any doubt: the caller then builds it
/// with Cargo.
///
/// `profile` names the output folder the binary must sit in, `debug` or
/// `release`, so a caller never receives a binary of another profile.
///
/// Up to date means that no source Cargo lists for the binary, no manifest
/// above one, and neither the workspace lockfile nor its Cargo configuration is
/// newer than the binary. An edit made while the binary was still building is
/// older than it, and goes unseen.
///
/// The answer holds for the life of the process.
pub fn fresh_binary(name: &str, profile: &str) -> Option<PathBuf> {
    static ANSWERS: Mutex<BTreeMap<(String, String), Option<PathBuf>>> =
        Mutex::new(BTreeMap::new());
    ANSWERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry((name.to_owned(), profile.to_owned()))
        .or_insert_with(|| {
            // Baked per checkout: Cargo compiles this crate anew for each
            // workspace root, even in a shared target directory.
            let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2)?;
            let found = std::env::current_exe()
                .map_err(|error| format!("no path to this test: {error}"))
                .and_then(|test| find_fresh(&test, name, profile, checkout));
            found
                .inspect_err(|reason| eprintln!("prebuilt {profile} {name} not used: {reason}"))
                .ok()
        })
        .clone()
}

/// `name` in the nearest folder above `test` that holds both the binary and its
/// dep file, or why it cannot be used.
fn find_fresh(test: &Path, name: &str, profile: &str, checkout: &Path) -> Result<PathBuf, String> {
    let file_name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let dep_name = format!("{name}.d");
    let folder = test
        .ancestors()
        .skip(1)
        .find(|folder| folder.join(&file_name).is_file() && folder.join(&dep_name).is_file())
        .ok_or("no binary with a dep file above this test")?;
    if folder.file_name().and_then(|name| name.to_str()) != Some(profile) {
        return Err(format!("{} is another profile's", folder.display()));
    }
    let dep_file = folder.join(dep_name);
    let text = fs::read_to_string(&dep_file)
        .map_err(|error| format!("read {}: {error}", dep_file.display()))?;
    let sources = parse_dep_file(&text)
        .ok_or_else(|| format!("{} is not one rule with sources", dep_file.display()))?;
    let binary = folder.join(file_name);
    check_fresh(&binary, &sources, checkout)?;
    Ok(binary)
}

/// The sources in a dep file Cargo wrote for one binary: `target: source …` on
/// one line. Cargo escapes a space as `\ ` and nothing else, so any other
/// backslash is a Windows separator. `None` for any other shape.
fn parse_dep_file(text: &str) -> Option<Vec<PathBuf>> {
    let mut rules = text.lines().filter(|line| !line.trim().is_empty());
    let rule = rules.next()?;
    if rules.next().is_some() {
        return None;
    }
    // A drive colon is followed by a separator, never by a bare space.
    let (_target, sources) = rule.split_once(": ")?;

    let mut paths = Vec::new();
    let mut path = String::new();
    let mut chars = sources.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&' ') => {
                chars.next();
                path.push(' ');
            }
            ' ' => paths.push(std::mem::take(&mut path)),
            _ => path.push(c),
        }
    }
    paths.push(path);
    paths.retain(|path| !path.is_empty());
    (!paths.is_empty()).then(|| paths.into_iter().map(PathBuf::from).collect())
}

/// Errs with the reason unless every one of `sources` lies in `checkout`
/// itself, not in a checkout nested inside it, and none of the binary's inputs
/// is newer than `binary`.
fn check_fresh(binary: &Path, sources: &[PathBuf], checkout: &Path) -> Result<(), String> {
    let built = modified(binary)?;
    let mut inputs = vec![checkout.join("Cargo.toml"), checkout.join("Cargo.lock")];
    for optional in [
        ".cargo/config.toml",
        ".cargo/config",
        "rust-toolchain.toml",
        "rust-toolchain",
    ] {
        let path = checkout.join(optional);
        if exists(&path)? {
            inputs.push(path);
        }
    }

    let mut folders = BTreeSet::new();
    for source in sources {
        let source = without_parent_steps(source);
        if !source.starts_with(checkout) {
            return Err(format!("{} is outside this checkout", source.display()));
        }
        for folder in source.ancestors().skip(1) {
            if folder == checkout || !folders.insert(folder.to_path_buf()) {
                break;
            }
            if exists(&folder.join("Cargo.lock"))? {
                return Err(format!("{} is another checkout", folder.display()));
            }
            let manifest = folder.join("Cargo.toml");
            if exists(&manifest)? {
                inputs.push(manifest);
            }
        }
        inputs.push(source);
    }

    for input in inputs {
        if modified(&input)? > built {
            return Err(format!("{} is newer", input.display()));
        }
    }
    Ok(())
}

/// `path` with each `..` resolved by name, as in the path of an
/// `include_str!("../…")`.
fn without_parent_steps(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        if component == Component::ParentDir {
            resolved.pop();
        } else {
            resolved.push(component);
        }
    }
    resolved
}

fn exists(path: &Path) -> Result<bool, String> {
    path.try_exists()
        .map_err(|error| format!("look for {}: {error}", path.display()))
}

fn modified(path: &Path) -> Result<SystemTime, String> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .map_err(|error| format!("date {}: {error}", path.display()))
}

#[cfg(test)]
mod tests;
