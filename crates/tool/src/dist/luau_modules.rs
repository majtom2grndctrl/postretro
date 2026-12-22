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

/// A file the start script requires, and its text without comments.
pub(super) struct RequiredModule {
    pub(super) path: PathBuf,
    pub(super) code: String,
}

/// Every file under `mod_root` that `script` reaches through literal `require`
/// calls, directly or through another module.
///
/// Comments count for nothing, as in a TypeScript bundle, which drops them. A
/// request naming no file is skipped: it is an engine-owned module (`postretro`,
/// `postretro/ui`) or the literal head of a computed path.
pub(super) fn required_modules(
    script: &str,
    mod_root: &Path,
) -> Result<Vec<RequiredModule>, String> {
    let mut modules = Vec::new();
    let mut seen = BTreeSet::new();
    let mut pending = module_paths(&without_comments(script), mod_root);
    while let Some(path) = pending.pop() {
        if !path.is_file() || !seen.insert(path.clone()) {
            continue;
        }
        let bytes = fs::read(&path)
            .map_err(|error| format!("read required module {}: {error}", path.display()))?;
        let code = without_comments(&String::from_utf8_lossy(&bytes));
        pending.extend(module_paths(&code, mod_root));
        modules.push(RequiredModule { path, code });
    }
    Ok(modules)
}

/// `script` with each comment replaced by a space. Strings are kept whole, so a
/// `--` inside one starts no comment.
fn without_comments(script: &str) -> String {
    let mut code = String::with_capacity(script.len());
    let mut rest = script;
    while let Some(next) = rest.chars().next() {
        if let Some(comment) = rest.strip_prefix("--") {
            let end = long_bracket_len(comment)
                .or_else(|| comment.find('\n'))
                .unwrap_or(comment.len());
            code.push(' ');
            rest = &comment[end..];
            continue;
        }
        let end = match next {
            '"' | '\'' | '`' => quoted_len(rest),
            _ => long_bracket_len(rest).unwrap_or(next.len_utf8()),
        };
        code.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    code
}

/// The length of the `[[...]]` or `[=[...]=]` that opens `text`, if one does.
fn long_bracket_len(text: &str) -> Option<usize> {
    let after = text.strip_prefix('[')?;
    let level = after.len() - after.trim_start_matches('=').len();
    let body = after[level..].strip_prefix('[')?;
    let close = format!("]{}]", "=".repeat(level));
    let opened = text.len() - body.len();
    Some(
        body.find(&close)
            .map_or(text.len(), |at| opened + at + close.len()),
    )
}

/// The length of the quoted string that opens `text`, closing quote included.
/// An unclosed one ends with its line, as Luau ends it.
fn quoted_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    let mut at = 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            b'\n' => return at,
            byte if byte == bytes[0] => return at + 1,
            _ => {}
        }
        at += 1;
    }
    text.len()
}

fn module_paths(code: &str, mod_root: &Path) -> Vec<PathBuf> {
    require_literals(code)
        .into_iter()
        .filter_map(|request| module_path(mod_root, request))
        .collect()
}

/// The string literal each `require` in `code` is given: `require("./a")`,
/// `require "./a"` or `pcall(require, "./a")`.
fn require_literals(code: &str) -> Vec<&str> {
    const CALL: &str = "require";
    const QUOTES: [(&str, &str); 4] = [("\"", "\""), ("'", "'"), ("`", "`"), ("[[", "]]")];

    code.match_indices(CALL)
        .filter_map(|(start, _)| {
            let argument = code[start + CALL.len()..].trim_start();
            let argument = argument
                .strip_prefix(['(', ','])
                .unwrap_or(argument)
                .trim_start();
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
            local ok, f = pcall(require, "./f")
        "#;
        assert_eq!(
            module_paths(script, Path::new("mod")),
            [
                "mod/scripts/a.luau",
                "mod/scripts/b.luau",
                "mod/scripts/c.luau",
                "mod/d.luau",
                "mod/e.luau",
                "mod/f.luau"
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

    #[test]
    fn only_comments_are_dropped() {
        for (script, expected) in [
            ("a -- one\nb", "a  \nb"),
            ("a --[[ two\nlines ]] b", "a   b"),
            ("a --[=[ ]] ]=] b", "a   b"),
            ("a --[ one line\nb", "a  \nb"),
            ("a --[[ unclosed", "a  "),
            (r#"a "x -- y" b"#, r#"a "x -- y" b"#),
            (r#"a 'it\'s -- y' b"#, r#"a 'it\'s -- y' b"#),
            ("a [[x -- y]] b", "a [[x -- y]] b"),
            ("a \"unclosed\nb -- c", "a \"unclosed\nb  "),
            ("t[u[1]] -- é\né", "t[u[1]]  \né"),
        ] {
            assert_eq!(without_comments(script), expected, "{script}");
        }
    }
}
