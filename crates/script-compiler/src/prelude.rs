//! The SDK prelude: `<sdk_root>/prelude.ts` bundled into one script, and where
//! that script may be cut so that it evaluates a piece at a time.
//! See: context/lib/scripting.md §7 (SDK Library)

use std::ops::Range;
use std::path::Path;

use anyhow::{Context, Result};
use swc_ecma_ast::Module;

use super::{BundledModule, bundle_module, emit_module};

/// A piece closes before the statement that would take it past this. Parsing is
/// most of a piece's time, and goes by its length.
const PIECE_BYTES: usize = 4 * 1024;

/// Bundle the SDK prelude rooted at `<sdk_root>/prelude.ts`.
pub fn bundle_prelude(sdk_root: &Path) -> Result<String> {
    Ok(prelude_statements(sdk_root)?.concat())
}

/// Bundle the SDK prelude and write it to `out_path`, creating the parent
/// directory if needed.
pub fn write_prelude(sdk_root: &Path, out_path: &Path) -> Result<()> {
    write(out_path, &bundle_prelude(sdk_root)?)
}

/// [`write_prelude`], and to `pieces_path` a Rust array of the byte range of each
/// piece. Evaluated in order in one context, the pieces do what the whole does.
pub fn write_prelude_in_pieces(sdk_root: &Path, out_path: &Path, pieces_path: &Path) -> Result<()> {
    let statements = prelude_statements(sdk_root)?;
    write(out_path, &statements.concat())?;
    write(pieces_path, &format!("{:?}", cut(&statements, PIECE_BYTES)))
}

/// The prelude's top-level statements, each as its own text.
fn prelude_statements(sdk_root: &Path) -> Result<Vec<String>> {
    let entry_path = sdk_root.join("prelude.ts");
    // swc resolves relative imports against a stable absolute path.
    let entry = std::fs::canonicalize(&entry_path).with_context(|| {
        format!(
            "failed to locate prelude entry `{}` (expected `<sdk-root>/prelude.ts`)",
            entry_path.display(),
        )
    })?;
    let BundledModule { cm, module, .. } = bundle_module(&entry, true)?;
    let statements = module.body.into_iter().map(|statement| {
        let mut text = emit_module(
            &cm,
            &Module {
                body: vec![statement],
                ..Module::default()
            },
        )?;
        if !text.ends_with('\n') {
            text.push('\n');
        }
        Ok(text)
    });
    statements.collect()
}

/// Consecutive `statements` joined into pieces of at most `most` bytes. One
/// longer than that is a piece of its own.
fn cut(statements: &[String], most: usize) -> Vec<Range<usize>> {
    let mut pieces: Vec<Range<usize>> = Vec::new();
    let mut end = 0;
    for statement in statements {
        let start = end;
        end += statement.len();
        match pieces.last_mut() {
            Some(piece) if end - piece.start <= most => piece.end = end,
            _ => pieces.push(start..end),
        }
    }
    pieces
}

fn write(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create output directory `{}`", parent.display()))?;
    }
    std::fs::write(path, text)
        .with_context(|| format!("failed to write output `{}`", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_closes_before_the_statement_that_would_make_it_too_long() {
        let statements = ["aaaa", "bbbb", "c", "dddddddddddd", "e"].map(str::to_owned);
        assert_eq!(cut(&statements, 9), [0..9, 9..21, 21..22]);
        assert!(cut(&[], 9).is_empty());
    }

    #[test]
    fn the_sdk_prelude_is_cut_between_statements_and_loses_none() {
        let sdk_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/lib");
        let statements = prelude_statements(&sdk_root).unwrap();
        let pieces = cut(&statements, PIECE_BYTES);
        assert!(pieces.len() > 1);
        assert_eq!(pieces[0].start, 0);
        assert!(pieces.windows(2).all(|pair| pair[0].end == pair[1].start));
        assert_eq!(
            pieces.last().unwrap().end,
            statements.iter().map(String::len).sum::<usize>()
        );
        let longest = statements.iter().map(String::len).max().unwrap();
        let most = PIECE_BYTES.max(longest);
        assert!(pieces.iter().all(|piece| piece.len() <= most));
    }
}
