//! The modules a Luau start script requires, found by reading its text.
//!
//! A bundled TypeScript entry carries its imports, so the level scan sees a
//! catalog in any file. A Luau entry ships as it is and requires its modules at
//! run time; this walk gives the scan the same reach.
//!
//! See: context/lib/build_pipeline.md §Shipped level set

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// The source of every file under `mod_root` that `script` reaches through literal
/// `require` calls, directly or through another module.
///
/// A request naming no file is skipped: it is an engine-owned module
/// (`postretro`, `postretro/ui`), a call in a comment, or the literal head of a
/// computed path, and none of those can name a level.
pub(super) fn required_sources(script: &str, mod_root: &Path) -> Result<Vec<String>, String> {
    let mut sources = Vec::new();
    let mut seen = BTreeSet::new();
    let mut pending = module_paths(script, mod_root);
    while let Some(path) = pending.pop() {
        if !path.is_file() || !seen.insert(path.clone()) {
            continue;
        }
        let bytes = fs::read(&path)
            .map_err(|error| format!("read required module {}: {error}", path.display()))?;
        let source = String::from_utf8_lossy(&bytes).into_owned();
        pending.extend(module_paths(&source, mod_root));
        sources.push(source);
    }
    Ok(sources)
}

fn module_paths(script: &str, mod_root: &Path) -> Vec<PathBuf> {
    require_literals(script)
        .into_iter()
        .filter_map(|request| module_path(mod_root, request))
        .collect()
}

/// The string literal each `require` in `script` is called with, in either call
/// form: `require("./a")` or `require "./a"`. Textual, like the level scan it
/// feeds, so a call in a comment counts.
fn require_literals(script: &str) -> Vec<&str> {
    const CALL: &str = "require";
    const QUOTES: [(&str, &str); 4] = [("\"", "\""), ("'", "'"), ("`", "`"), ("[[", "]]")];

    script
        .match_indices(CALL)
        .filter_map(|(start, _)| {
            let argument = script[start + CALL.len()..].trim_start();
            let argument = argument.strip_prefix('(').unwrap_or(argument).trim_start();
            QUOTES.iter().find_map(|(open, close)| {
                let (literal, _) = argument.strip_prefix(open)?.split_once(close)?;
                Some(literal)
            })
        })
        .collect()
}

/// Where the engine's resolver reads `request` from, or `None` for a path it
/// refuses. Mirrors `resolve_require_path` in
/// `crates/scripting-core/src/luau_require.rs`, which this VM-free tool cannot
/// link.
fn module_path(mod_root: &Path, request: &str) -> Option<PathBuf> {
    let request = request.trim();
    let relative = Path::new(request.strip_prefix("./").unwrap_or(request));
    let stays_in_mod = relative
        .components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir));
    if relative.as_os_str().is_empty() || request.contains('\\') || !stays_in_mod {
        return None;
    }
    let mut path = mod_root.join(relative);
    if path.extension().is_none() {
        path.set_extension("luau");
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_literal_call_form_resolves_as_the_engine_reads_it() {
        let script = r#"
            local a = require("./scripts/a")
            local b = require( './scripts/b.luau' )
            local c = require "scripts/c"
            local d = require [[./d]]
            local e = require(`./e`)
        "#;
        assert_eq!(
            module_paths(script, Path::new("mod")),
            [
                "mod/scripts/a.luau",
                "mod/scripts/b.luau",
                "mod/scripts/c.luau",
                "mod/d.luau",
                "mod/e.luau"
            ]
            .map(PathBuf::from)
        );
    }

    #[test]
    fn a_path_the_engine_refuses_or_computes_names_no_module() {
        let script = r#"
            require("../other/catalog")
            require("./scripts/../../other/catalog")
            require("/etc/catalog")
            require("scripts\\catalog")
            require("")
            require(name)
        "#;
        assert_eq!(
            module_paths(script, Path::new("mod")),
            Vec::<PathBuf>::new()
        );
    }
}
