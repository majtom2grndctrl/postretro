//! `postretro trenchbroom`: set up TrenchBroom for the project the tool runs
//! in. A verb group, as `map` is; `install` is its one verb so far.
//!
//! See: context/lib/build_pipeline.md §The project marker · §Custom FGD

use std::ffi::OsString;

mod apply;
#[cfg(test)]
mod docs_tests;
mod games;
mod generate;
mod install;
#[cfg(test)]
mod install_tests;
mod json;
mod marker;
mod plan;
mod preferences;

/// The verb group's help. A raw literal, as `main.rs`'s is, so indented
/// usage lines keep their indent.
pub(crate) const HELP: &str = r"Set up TrenchBroom for this project

USAGE:
  postretro trenchbroom install [--project <dir> | --manifest <path>]
      [--install-root <dir>] [--trenchbroom-dir <dir>] [--force] [--dry-run]

COMMANDS:
  install  Write the project's TrenchBroom game into TrenchBroom's games
           folder: a game config made from the SDK's, with the project's
           game name, mod and face defaults; postretro.fgd, carrying the
           SDK's classes and those of each FGD under [trenchbroom]
           definitions; the SDK's editor models; and the game path,
           the project's content/ folder. FGDs and models are linked, so
           edits reach TrenchBroom without a re-run; where the system
           refuses a link they are copied, and the report lists the copies.
           Run it again after an SDK update or a postretro.toml change; a
           run that would change nothing writes nothing. Restart
           TrenchBroom afterwards: it reads games only at startup.

OPTIONS:
  --trenchbroom-dir <dir>  TrenchBroom's user folder, for a portable
                           install. Default: ~/Library/Application
                           Support/TrenchBroom (macOS),
                           %APPDATA%\TrenchBroom (Windows), ~/.TrenchBroom
                           (Linux).
  --install-root <dir>     The install holding sdk/TrenchBroom/; defaults
                           to the one holding this executable.
  --force                  Take a game folder this project's install did
                           not write: another project's, or a hand
                           install. The install's own entries
                           (GameConfig.cfg, postretro.fgd, assets, linked
                           FGDs) are replaced; compilation and engine
                           profiles stay.
  --dry-run                Print every write the run would make, and
                           write nothing.

EXIT STATUS:
  0  installed, or nothing to change
  1  refused, and nothing written; or failed partway: run it again to
     finish
  2  bad arguments
";

pub(crate) fn run(args: Vec<OsString>) -> Result<i32, String> {
    let mut args = args.into_iter();
    let verb = args.next();
    match verb.as_ref().and_then(|verb| verb.to_str()) {
        Some("install") => install::run(args.collect()),
        Some("help" | "--help" | "-h") => {
            print!("{HELP}");
            Ok(0)
        }
        Some(other) => Ok(usage(&format!("unknown trenchbroom command `{other}`"))),
        None => Ok(usage("trenchbroom needs a command")),
    }
}

/// Print a usage error and the help; exit status 2.
fn usage(message: &str) -> i32 {
    eprintln!("postretro trenchbroom: {message}\n\n{HELP}");
    2
}
