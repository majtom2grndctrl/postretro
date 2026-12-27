//! `scripts-build` CLI driver — argv parsing only; bundling lives in `lib.rs`.
//! Governed by `context/lib/scripting.md`.
//!
//! **This tool bundles and transpiles, it does not type-check.** Run
//! `tsc --noEmit` in your editor or CI for type safety. The sidecar's job is to:
//!
//! 1. Bundle the entry TypeScript file with all of its relative imports
//!    (`./foo`, `../bar/baz`) into a single self-contained module via
//!    `swc_bundler`.
//! 2. Strip TypeScript-only syntax (annotations, interfaces, enums, etc.) from
//!    every loaded file before the bundler stitches them together.
//! 3. Drop any remaining `import`/`export` declarations whose specifiers are
//!    bare (e.g. `"postretro"`). All engine APIs are injected as globals by
//!    the QuickJS host; bare specifiers are external by definition. QuickJS
//!    evaluates scripts in script mode (not ES module mode), so any surviving
//!    `import`/`export` would cause a syntax error.
//!
//! The sidecar exists so the `postretro` *runtime* binary never links `swc_*`
//! crates (which add meaningful binary size). Build-time prelude generation
//! uses this crate as a `[build-dependencies]` entry in `postretro/Cargo.toml`,
//! which does not affect the shipped engine binary. The `--dep-json` flag emits
//! a machine-readable dependency report (entry, output, dependencies) consumed
//! by the engine's staged manifest builder to track which source files belong to
//! the active mod-init dependency set.
//!
//! # CLI
//!
//! ```text
//! scripts-build --in <INPUT.ts> --out <OUTPUT.js>
//! scripts-build --in <INPUT.ts> --out <OUTPUT.js> --dep-json
//! scripts-build --in <INPUT.ts> --out <OUTPUT.js> --light-table <TABLE.json> --manifest-out <MANIFEST.json> [--mod-root <DIR>] [--sdk-root <SDK_LIB_DIR>]
//! scripts-build --prelude --sdk-root <SDK_LIB_DIR> --out <OUTPUT.js>
//! scripts-build --sky-document --in <skies.ts|skies.luau> --out <SKIES.json> [--mod-root <DIR>] [--sdk-root <SDK_LIB_DIR>]
//! ```
//!
//! `--sky-document` evaluates a mod's sky module alone and writes the versioned
//! document `crates/sky` reads (`sky_document.rs`).
//!
//! The `--light-table` file is a `LightTable` JSON document. Its lights,
//! `mapMembers` and `mapGroups` are what build-side `getMapEntities` and
//! `getMapGroups` answer from. A script warning goes to the error output, with
//! the evaluation's own errors.
//! A TypeScript or JavaScript data script is evaluated after the SDK prelude,
//! read from `--sdk-root` or else from the `sdk/lib/` the binary sits beside
//! (`sdk_root_beside`).
//!
//! In `--prelude` mode the bundler entry is `<SDK_LIB_DIR>/prelude.ts` and every named
//! export is rewritten as a `globalThis.<name> = <name>` assignment so the
//! resulting script, when evaluated in a QuickJS context, installs the SDK
//! library symbols as globals visible to subsequent user scripts. See
//! `context/lib/scripting.md §8` for the prelude design.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow, bail};
use postretro_level_format::light_membership::LightTable;
use postretro_script_compiler::{
    bundle_entry, bundle_entry_with_dependencies, light_membership::emit_light_membership_manifest,
    sky_document::evaluate_sky_document, write_prelude,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("scripts-build: {e:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let mode = parse_args()?;

    match mode {
        CliMode::SkyDocument {
            input,
            output,
            mod_root,
            sdk_root,
        } => {
            let mod_root = mod_root
                .or_else(|| input.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from("."));
            let sdk_root = match sdk_root {
                Some(sdk_root) => Some(sdk_root),
                None if is_luau_source(&input) => None,
                None => Some(sdk_root_beside_current_exe()?),
            };
            let entry = std::fs::canonicalize(&input)
                .with_context(|| format!("failed to locate input `{}`", input.display()))?;
            let document = evaluate_sky_document(&entry, &mod_root, sdk_root.as_deref())?;
            atomic_write(&output, document.as_bytes())
                .with_context(|| format!("failed to write output `{}`", output.display()))?;
        }
        CliMode::Bundle {
            input,
            output,
            dep_json,
            light_table,
            manifest_out,
            mod_root,
            sdk_root,
        } => {
            // Canonicalize so swc resolves relative imports against a stable
            // absolute path regardless of the cwd at invocation.
            let entry = std::fs::canonicalize(&input)
                .with_context(|| format!("failed to locate input `{}`", input.display()))?;
            let bundled = if is_luau_source(&entry) {
                postretro_script_compiler::BundleWithDependencies {
                    js: std::fs::read_to_string(&entry).with_context(|| {
                        format!("failed to read Luau input `{}`", entry.display())
                    })?,
                    dependencies: vec![entry.clone()],
                }
            } else if dep_json {
                bundle_entry_with_dependencies(&entry)?
            } else {
                postretro_script_compiler::BundleWithDependencies {
                    js: bundle_entry(&entry)?,
                    dependencies: Vec::new(),
                }
            };
            if let Some(parent) = output.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent).with_context(|| {
                    format!("failed to create output directory `{}`", parent.display())
                })?;
            }
            atomic_write(&output, bundled.js.as_bytes())
                .with_context(|| format!("failed to write output `{}`", output.display()))?;
            if let (Some(light_table), Some(manifest_out)) = (light_table, manifest_out) {
                let table_json = std::fs::read_to_string(&light_table).with_context(|| {
                    format!("failed to read light table `{}`", light_table.display())
                })?;
                let table: LightTable = serde_json::from_str(&table_json).with_context(|| {
                    format!("failed to parse light table `{}`", light_table.display())
                })?;
                let default_mod_root = entry.parent().unwrap_or_else(|| std::path::Path::new("."));
                // Only a TypeScript or JavaScript script runs the prelude, so a
                // Luau one works wherever this binary sits.
                let sdk_root = match sdk_root {
                    Some(sdk_root) => Some(sdk_root),
                    None if is_luau_source(&entry) => None,
                    None => Some(sdk_root_beside_current_exe()?),
                };
                let manifest = emit_light_membership_manifest(
                    &bundled.js,
                    &entry,
                    mod_root.as_deref().unwrap_or(default_mod_root),
                    sdk_root.as_deref(),
                    &table,
                )
                .with_context(|| {
                    format!(
                        "failed to derive light-membership manifest for `{}`",
                        entry.display()
                    )
                })?;
                if let Some(parent) = manifest_out.parent()
                    && !parent.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(parent).with_context(|| {
                        format!(
                            "failed to create manifest output directory `{}`",
                            parent.display()
                        )
                    })?;
                }
                atomic_write(&manifest_out, &serde_json::to_vec(&manifest)?).with_context(
                    || {
                        format!(
                            "failed to write light-membership manifest `{}`",
                            manifest_out.display()
                        )
                    },
                )?;
            }
            if dep_json {
                let output = std::fs::canonicalize(&output).with_context(|| {
                    format!("failed to canonicalize output `{}`", output.display())
                })?;
                let report = serde_json::json!({
                    "entry": entry,
                    "output": output,
                    "dependencies": bundled.dependencies,
                });
                println!("{}", serde_json::to_string(&report)?);
            }
        }
        CliMode::Prelude { sdk_root, output } => {
            write_prelude(&sdk_root, &output)?;
        }
    }

    Ok(())
}

/// Write `bytes` to `<target>.tmp.<pid>` beside `target`, then rename it into
/// place. A reader never observes a truncated or half-written output: the
/// engine reads `start-script.js` right after this process exits, and a second
/// `scripts-build` bundling the same entry (a concurrent mod-init, a hot
/// reload racing a startup scan) would otherwise truncate the file under it.
/// The scratch name matches the shape `postretro dist` already excludes.
fn atomic_write(target: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let file_name = target
        .file_name()
        .ok_or_else(|| anyhow!("output `{}` has no file name", target.display()))?;
    let mut tmp_name = file_name.to_os_string();
    tmp_name.push(format!(".tmp.{}", std::process::id()));
    let tmp_path = target.with_file_name(tmp_name);
    std::fs::write(&tmp_path, bytes)
        .with_context(|| format!("failed to write `{}`", tmp_path.display()))?;
    std::fs::rename(&tmp_path, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        anyhow!(
            "failed to rename `{}` -> `{}`: {e}",
            tmp_path.display(),
            target.display()
        )
    })
}

/// Parsed command-line invocation: either bundle a user entry script or build
/// the SDK-library prelude. The two modes share output handling but differ in
/// how the entry is located and how exports survive into the output JS.
enum CliMode {
    Bundle {
        input: PathBuf,
        output: PathBuf,
        dep_json: bool,
        light_table: Option<PathBuf>,
        manifest_out: Option<PathBuf>,
        mod_root: Option<PathBuf>,
        sdk_root: Option<PathBuf>,
    },
    Prelude {
        sdk_root: PathBuf,
        output: PathBuf,
    },
    SkyDocument {
        input: PathBuf,
        output: PathBuf,
        mod_root: Option<PathBuf>,
        sdk_root: Option<PathBuf>,
    },
}

fn parse_args() -> Result<CliMode> {
    // Tiny hand-rolled parser. Two modes:
    //   * `--in <path> --out <path>` — bundle a user entry script.
    //   * `--prelude --sdk-root <dir> --out <path>` — bundle `<dir>/prelude.ts`
    //     with named exports rewritten as `globalThis.<name> = <name>`.
    let mut input: Option<PathBuf> = None;
    let mut output: Option<PathBuf> = None;
    let mut sdk_root: Option<PathBuf> = None;
    let mut prelude = false;
    let mut dep_json = false;
    let mut sky_document = false;
    let mut light_table: Option<PathBuf> = None;
    let mut manifest_out: Option<PathBuf> = None;
    let mut mod_root: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--in" => {
                input = Some(
                    args.next()
                        .ok_or_else(|| anyhow!("`--in` requires a path argument"))?
                        .into(),
                );
            }
            "--out" => {
                output = Some(
                    args.next()
                        .ok_or_else(|| anyhow!("`--out` requires a path argument"))?
                        .into(),
                );
            }
            "--prelude" => {
                prelude = true;
            }
            "--dep-json" => {
                dep_json = true;
            }
            "--sky-document" => {
                sky_document = true;
            }
            "--light-table" => {
                light_table = Some(
                    args.next()
                        .ok_or_else(|| anyhow!("`--light-table` requires a path argument"))?
                        .into(),
                );
            }
            "--manifest-out" => {
                manifest_out = Some(
                    args.next()
                        .ok_or_else(|| anyhow!("`--manifest-out` requires a path argument"))?
                        .into(),
                );
            }
            "--mod-root" => {
                mod_root = Some(
                    args.next()
                        .ok_or_else(|| anyhow!("`--mod-root` requires a path argument"))?
                        .into(),
                );
            }
            "--sdk-root" => {
                sdk_root = Some(
                    args.next()
                        .ok_or_else(|| anyhow!("`--sdk-root` requires a path argument"))?
                        .into(),
                );
            }
            "-h" | "--help" => {
                print_usage();
                std::process::exit(0);
            }
            other => bail!(
                "unknown argument `{other}` (expected `--in <path> --out <path>` \
                 or `--prelude --sdk-root <dir> --out <path>`)"
            ),
        }
    }
    let output = output.ok_or_else(|| anyhow!("missing `--out <path>`"))?;
    if light_table.is_some() != manifest_out.is_some() {
        bail!("`--light-table` and `--manifest-out` must be supplied together");
    }
    if sky_document {
        if prelude || dep_json || light_table.is_some() {
            bail!("`--sky-document` takes only `--in`, `--out`, `--mod-root` and `--sdk-root`");
        }
        let input = input.ok_or_else(|| anyhow!("missing `--in <path>`"))?;
        return Ok(CliMode::SkyDocument {
            input,
            output,
            mod_root,
            sdk_root,
        });
    }
    if prelude {
        if input.is_some() {
            bail!("`--in` is incompatible with `--prelude`");
        }
        if dep_json {
            bail!("`--dep-json` is incompatible with `--prelude`");
        }
        if light_table.is_some() {
            bail!("`--light-table` and `--manifest-out` are incompatible with `--prelude`");
        }
        if mod_root.is_some() {
            bail!("`--mod-root` is incompatible with `--prelude`");
        }
        let sdk_root =
            sdk_root.ok_or_else(|| anyhow!("`--prelude` requires `--sdk-root <dir>`"))?;
        Ok(CliMode::Prelude { sdk_root, output })
    } else {
        let input = input.ok_or_else(|| anyhow!("missing `--in <path>`"))?;
        if mod_root.is_some() && light_table.is_none() {
            bail!("`--mod-root` is only valid with `--light-table` and `--manifest-out`");
        }
        if sdk_root.is_some() && light_table.is_none() {
            bail!(
                "`--sdk-root` is only valid with `--prelude`, or with `--light-table` and `--manifest-out`"
            );
        }
        Ok(CliMode::Bundle {
            input,
            output,
            dep_json,
            light_table,
            manifest_out,
            mod_root,
            sdk_root,
        })
    }
}

/// [`sdk_root_beside`] for this process's own executable.
fn sdk_root_beside_current_exe() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("failed to locate the scripts-build executable")?;
    let exe_dir = exe
        .parent()
        .ok_or_else(|| anyhow!("scripts-build executable `{}` has no parent", exe.display()))?;
    sdk_root_beside(exe_dir).ok_or_else(|| {
        anyhow!(
            "cannot find the SDK library (`sdk/lib/prelude.ts`) beside scripts-build in `{}`; \
             pass `--sdk-root <SDK_LIB_DIR>`, the `sdk/lib` directory holding `prelude.ts`",
            exe_dir.display()
        )
    })
}

/// The `sdk/lib/` directory for a binary in `exe_dir`: an SDK bundle keeps it
/// one level above `bin/`, and a checkout two levels above `target/<profile>/`
/// (three for `target/<triple>/<profile>/`). Resolved at run time because a
/// path baked at compile time names the build machine, which a bundle
/// downloaded elsewhere does not have.
fn sdk_root_beside(exe_dir: &Path) -> Option<PathBuf> {
    exe_dir
        .ancestors()
        .skip(1)
        .take(3)
        .map(|ancestor| ancestor.join("sdk").join("lib"))
        .find(|sdk_root| sdk_root.join("prelude.ts").is_file())
}

const USAGE: &str = "\
scripts-build — bundle and transpile TypeScript to JavaScript (no type checking).

USAGE:
    scripts-build --in <INPUT.ts> --out <OUTPUT.js> [--dep-json] [--light-table <TABLE.json> --manifest-out <MANIFEST.json> [--mod-root <DIR>] [--sdk-root <SDK_LIB_DIR>]]

    scripts-build --prelude --sdk-root <SDK_LIB_DIR> --out <OUTPUT.js>

    scripts-build --sky-document --in <skies.ts|skies.luau> --out <SKIES.json> [--mod-root <DIR>] [--sdk-root <SDK_LIB_DIR>]

    scripts-build -h | --help

Run `tsc --noEmit` in your editor or CI for type safety.";

fn print_usage() {
    eprintln!("{USAGE}");
}

fn is_luau_source(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("luau"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Flag-shaped names: `-x` or `--name`.
    fn is_flag_name(token: &str) -> bool {
        let bytes = token.as_bytes();
        match bytes {
            [b'-', c] => c.is_ascii_alphabetic(),
            [b'-', b'-', first, rest @ ..] => {
                first.is_ascii_lowercase()
                    && rest
                        .iter()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
            }
            _ => false,
        }
    }

    /// Every flag-shaped string literal (`"--name"`) in the top-level item of
    /// `source` that begins at `marker`, read up to that item's closing brace.
    fn parser_flags(source: &str, marker: &str) -> std::collections::BTreeSet<String> {
        let start = source.find(marker).expect("parser item is present");
        let item = &source[start..];
        let item = &item[..item.find("\n}\n").expect("parser item closes")];
        item.split('"')
            .filter(|piece| is_flag_name(piece))
            .map(str::to_owned)
            .collect()
    }

    /// Every flag-shaped word the help text names.
    fn help_flags(help: &str) -> std::collections::BTreeSet<String> {
        help.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter(|word| is_flag_name(word))
            .map(str::to_owned)
            .collect()
    }

    /// The parser and the help name the same flags, apart from `-h`/`--help`
    /// and `foreign` (another program's flags the help mentions).
    fn assert_help_matches_parser(source: &str, marker: &str, help: &str, foreign: &[&str]) {
        let exempt =
            |flag: &String| flag != "-h" && flag != "--help" && !foreign.contains(&flag.as_str());
        let parsed: std::collections::BTreeSet<_> = parser_flags(source, marker)
            .into_iter()
            .filter(exempt)
            .collect();
        let listed: std::collections::BTreeSet<_> =
            help_flags(help).into_iter().filter(exempt).collect();
        assert!(!parsed.is_empty(), "no flags found in `{marker}`");
        let undocumented: Vec<_> = parsed.difference(&listed).collect();
        let unparsed: Vec<_> = listed.difference(&parsed).collect();
        assert!(
            undocumented.is_empty() && unparsed.is_empty(),
            "help and parser disagree: parsed but missing from help {undocumented:?}; \
             in help but never parsed {unparsed:?}"
        );
    }

    #[test]
    fn help_lists_every_flag_the_parser_accepts() {
        assert_help_matches_parser(include_str!("main.rs"), "fn parse_args()", USAGE, &[]);
    }

    #[test]
    fn the_sdk_library_is_found_above_a_bundle_bin_and_a_checkout_target() {
        let root = std::env::temp_dir().join(format!(
            "postretro-scripts-build-sdk-root-{}",
            std::process::id()
        ));
        let sdk_lib = root.join("sdk").join("lib");
        std::fs::create_dir_all(&sdk_lib).unwrap();
        std::fs::write(sdk_lib.join("prelude.ts"), "").unwrap();

        for exe_dir in [
            "bin",
            "target/debug",
            "target/x86_64-pc-windows-msvc/release",
        ] {
            assert_eq!(
                sdk_root_beside(&root.join(exe_dir)),
                Some(sdk_lib.clone()),
                "{exe_dir}"
            );
        }
        assert_eq!(
            sdk_root_beside(&root.join("a/b/c/d")),
            None,
            "the search stops three levels up"
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
