//! `postretro trenchbroom install`: its arguments, the paths it resolves,
//! and its report. What it writes is planned in `plan.rs` and carried out
//! in `apply.rs`.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::editor_process::{Detection, Detector, System};
use crate::engine_trees::{self, INSTALL_ROOT_FLAG};
use crate::flag::match_flag;
use crate::project::ProjectLocation;

use super::HELP;
use super::apply::{self, Linker, SystemLinker};
use super::games;
use super::generate::{ASSETS_DIR, CONFIG_FILE, FGD_FILE};
use super::plan::{self, Inputs};

const TRENCHBROOM_DIR_FLAG: &str = "--trenchbroom-dir";

/// Where the SDK's TrenchBroom game sits under the install root.
const SDK_GAME_DIR: [&str; 2] = ["sdk", "TrenchBroom"];

/// What a run talks to besides the file system. Tests substitute each.
pub(super) struct Seams<'a> {
    pub(super) detector: &'a dyn Detector,
    pub(super) linker: &'a dyn Linker,
    /// Runs ahead of each step, by index; an error stops the run there.
    pub(super) before_step: &'a dyn Fn(usize) -> Result<(), String>,
}

/// Everything one run prints, and its exit status. A refusal is an `Err`
/// instead, which `main` prints with exit status 1; a run stopped partway
/// is an `Output` with status 1, so the steps it planned still print.
#[derive(Debug)]
pub(super) struct Output {
    pub(super) code: i32,
    pub(super) stdout: String,
    pub(super) stderr: String,
}

struct Args {
    location: ProjectLocation,
    install_root: Option<PathBuf>,
    user_folder: Option<PathBuf>,
    force: bool,
    dry_run: bool,
}

pub(super) fn run(args: Vec<OsString>) -> Result<i32, String> {
    let working_directory =
        std::env::current_dir().map_err(|error| format!("read the working directory: {error}"))?;
    let seams = Seams {
        detector: &System,
        linker: &SystemLinker,
        before_step: &|_| Ok(()),
    };
    let output = execute(&args, &working_directory, &seams)?;
    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    Ok(output.code)
}

pub(super) fn execute(
    args: &[OsString],
    working_directory: &Path,
    seams: &Seams<'_>,
) -> Result<Output, String> {
    let args = match parse(args) {
        Ok(Some(args)) => args,
        Ok(None) => {
            return Ok(Output {
                code: 0,
                stdout: HELP.to_string(),
                stderr: String::new(),
            });
        }
        Err(message) => {
            return Ok(Output {
                code: 2,
                stdout: String::new(),
                stderr: format!("postretro trenchbroom install: {message}\n\n{HELP}"),
            });
        }
    };
    let dry_run = args.dry_run;
    let inputs = resolve(args, working_directory)?;
    let plan = plan::plan(&inputs)?;

    let mut stdout = String::new();
    let _ = writeln!(
        stdout,
        "TrenchBroom game `{}` for {}\nGame folder: {}",
        inputs.settings.game,
        inputs.manifest.display(),
        plan.game_folder.display()
    );
    for note in &plan.notes {
        let _ = writeln!(stdout, "{note}");
    }
    for step in &plan.steps {
        let _ = writeln!(stdout, "  {}", step.describe());
    }
    let mut copies: Vec<String> = plan.kept_copies.clone();
    let mut code = 0;
    let mut stderr = String::new();
    if plan.steps.is_empty() {
        let _ = writeln!(stdout, "Up to date: nothing to write.");
    } else if dry_run {
        let _ = writeln!(stdout, "Dry run: nothing written.");
    } else {
        match apply::apply(&plan.steps, seams.linker, seams.before_step) {
            Ok(applied) => {
                copies.extend(file_names(&applied.copies));
                let _ = writeln!(stdout, "Installed: {} writes.", applied.written);
                if let Some(notice) = notice(seams.detector.detect()) {
                    let _ = writeln!(stderr, "{notice}");
                }
            }
            Err(stopped) => {
                copies.extend(file_names(&stopped.copies));
                stderr = stopped_partway(&mut stdout, plan.steps.len(), &stopped);
                code = 1;
            }
        }
    }
    if !copies.is_empty() {
        // True of a copy this run made, a run stopped partway included, and
        // of one an earlier run made that still matches its source.
        let _ = writeln!(
            stdout,
            "Copied, not linked, where the system refused a link. A copy does not follow its \
             source: run the install again after the source changes."
        );
        for name in &copies {
            let _ = writeln!(stdout, "  {}", plan.game_folder.join(name).display());
        }
    }
    Ok(Output {
        code,
        stdout,
        stderr,
    })
}

fn file_names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
        .collect()
}

/// How far a run that failed got, on `stdout`, and the error it returns
/// for stderr; the run exits 1. The marker went first, so a run again
/// finishes without --force.
fn stopped_partway(stdout: &mut String, steps: usize, stopped: &apply::Stopped) -> String {
    if stopped.done == steps {
        let _ = writeln!(
            stdout,
            "Stopped at the end: all {steps} steps finished, but recording which entries are \
             copies in the install marker failed."
        );
    } else {
        let _ = writeln!(
            stdout,
            "Stopped partway: {} of {steps} steps done.",
            stopped.done
        );
    }
    format!(
        "postretro trenchbroom install: {}\nRun `postretro trenchbroom install` again to \
         finish.\n",
        stopped.error
    )
}

/// The line an install that wrote prints while TrenchBroom may be running.
pub(super) fn notice(detection: Detection) -> Option<String> {
    let rerun = "TrenchBroom reads its games only at startup: restart it, and if the game \
                 path did not take, run `postretro trenchbroom install` again.";
    match detection {
        Detection::Running => Some(format!("warning: TrenchBroom is running. {rerun}")),
        Detection::NotRunning => None,
        Detection::Unavailable => Some(format!(
            "note: TrenchBroom detection is unavailable on this system. If TrenchBroom is \
             running, {}",
            rerun.replacen("TrenchBroom reads", "it reads", 1)
        )),
    }
}

/// `Ok(None)` for `--help`.
fn parse(args: &[OsString]) -> Result<Option<Args>, String> {
    let mut parsed = Args {
        location: ProjectLocation::default(),
        install_root: None,
        user_folder: None,
        force: false,
        dry_run: false,
    };
    let mut index = 0;
    while index < args.len() {
        let token = args[index].to_str().unwrap_or_default();
        let next = args.get(index + 1);
        let consumed = parsed.location.absorb(token, next)?;
        if consumed > 0 {
            index += consumed;
            continue;
        }
        match token {
            "-h" | "--help" => return Ok(None),
            "--force" => parsed.force = true,
            "--dry-run" => parsed.dry_run = true,
            _ => {
                let mut matched_path = false;
                for (flag, slot) in [
                    (INSTALL_ROOT_FLAG, &mut parsed.install_root),
                    (TRENCHBROOM_DIR_FLAG, &mut parsed.user_folder),
                ] {
                    let Some(matched) = match_flag(token, next, flag) else {
                        continue;
                    };
                    let value = matched
                        .value
                        .ok_or_else(|| format!("{flag} requires a path"))?;
                    if slot.replace(PathBuf::from(value.into_owned())).is_some() {
                        return Err(format!("{flag} may be given only once"));
                    }
                    index += matched.tokens;
                    matched_path = true;
                    break;
                }
                if matched_path {
                    continue;
                }
                return Err(format!(
                    "unexpected argument `{}`",
                    args[index].to_string_lossy()
                ));
            }
        }
        index += 1;
    }
    Ok(Some(parsed))
}

/// The project, the SDK and TrenchBroom's folder, each absolute; the
/// project's root and manifest canonical, so one project reached by
/// different paths is one project.
fn resolve(mut args: Args, working_directory: &Path) -> Result<Inputs, String> {
    args.location.rebase(working_directory);
    let project = args.location.open(working_directory)?;
    let canonical = |path: &Path| {
        fs::canonicalize(path).map_err(|error| format!("resolve {}: {error}", path.display()))
    };
    let project_root = canonical(project.root())?;
    let manifest = canonical(project.manifest_path())?;

    let install_root = match args.install_root {
        Some(root) => resolved(&working_directory.join(root)),
        None => engine_trees::default_install_root()?,
    };
    let sdk = SDK_GAME_DIR
        .iter()
        .fold(install_root, |path, part| path.join(part));
    for (name, is_dir) in [(CONFIG_FILE, false), (FGD_FILE, false), (ASSETS_DIR, true)] {
        let path = sdk.join(name);
        let present = if is_dir {
            path.is_dir()
        } else {
            path.is_file()
        };
        if !present {
            return Err(format!(
                "the SDK's TrenchBroom game has no {name} at {}.\n\n`sdk/TrenchBroom/` belongs \
                 to the engine install, not to your project. Run the tool from an SDK bundle, \
                 or name the install with {INSTALL_ROOT_FLAG} <dir>.",
                path.display()
            ));
        }
    }
    let sdk = canonical(&sdk)?;
    let user_folder = match args.user_folder {
        Some(folder) => resolved(&working_directory.join(folder)),
        None => games::default_user_folder()?,
    };

    Ok(Inputs {
        project_root,
        manifest,
        mod_name: project.mod_name().to_string(),
        settings: project.manifest().trenchbroom.clone(),
        sdk,
        user_folder,
        force: args.force,
    })
}

/// `path` with its links and `..` resolved as far as it exists; a part that
/// does not exist yet, such as a TrenchBroom folder never created, follows
/// as written, and a `..` after it steps back over it. What exists after
/// such a step back, a link among it, resolves too.
fn resolved(path: &Path) -> PathBuf {
    if let Ok(real) = fs::canonicalize(path) {
        return real;
    }
    let lexical = match (path.parent(), path.components().next_back()) {
        (Some(parent), Some(Component::ParentDir)) => {
            let base = resolved(parent);
            base.parent()
                .map_or_else(|| base.clone(), Path::to_path_buf)
        }
        (Some(parent), Some(Component::Normal(name))) => resolved(parent).join(name),
        _ => path.to_path_buf(),
    };
    fs::canonicalize(&lexical).unwrap_or(lexical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_steps_back_over_a_folder_not_there_yet() {
        let temp = tempfile::tempdir().expect("temporary folder");
        let root = fs::canonicalize(temp.path()).unwrap();
        assert_eq!(resolved(&root.join("missing/..")), root);
        assert_eq!(resolved(&root.join("missing/../tb")), root.join("tb"));
        assert_eq!(resolved(&root.join("a/b/../..")), root);
        assert_eq!(resolved(&root.join("new/tb")), root.join("new/tb"));
        // A link reached after stepping back over a missing part resolves.
        #[cfg(unix)]
        {
            fs::create_dir(root.join("real")).unwrap();
            std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
            assert_eq!(resolved(&root.join("missing/../link")), root.join("real"));
            assert_eq!(
                resolved(&root.join("missing/../link/tb")),
                root.join("real/tb")
            );
        }
    }
}
