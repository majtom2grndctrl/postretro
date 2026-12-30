//! `sdk-check`: the shipped tool's full acceptance, scripted.
//!
//! Every workspace test has a `Cargo.toml` ancestor and a cargo binary — the
//! two things an SDK bundle's recipient lacks. This command builds the bundle
//! exactly as `sdk-dist` does, copies it to a temp directory with no repository
//! above it, makes an external game project there by following the bundle's own
//! docs, bakes its fixture level with the bundle's `bin/prl-build` and boots it
//! headless through `bin/postretro run --headless`, captures it from a scripted
//! run, records a contact sheet and a video of another, then runs the bundle's
//! `bin/postretro dist` in it. A pass proves a game developer holding only a
//! bundle can build, run, capture, record and ship a level.
//!
//! No engine boot opens a window. The headless run needs no GPU. The capture
//! and video runs need a GPU or software adapter the engine accepts, and fail
//! without one; a hosted runner that has neither takes the exception the capture
//! step names, and its pass proves no drawing. The MP4 needs the machine's own
//! ffmpeg, and is skipped aloud without it unless `POSTRETRO_REQUIRE_GPU` is
//! set. Camera-route playback, the one windowed run that exits on its own, stays
//! out: it waits behind the first-launch accessibility panel of an app name that
//! has never launched.
//!
//! See: context/lib/build_pipeline.md §Distribution packaging (§SDK bundle)

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::dist::{self, binary_name};
use crate::{run_checked, workspace_root};

mod capture;
mod headless;
mod project;
mod verify;
mod video;

use capture::CaptureOutcome;
use verify::{ExpectedPayload, verify_payload};
use video::VideoOutcome;

/// The SDK bundle's fixed name under the workspace's `dist/`: the tool's
/// `SDK_BUNDLE_NAME`, which a test below pins by source text.
const SDK_BUNDLE_NAME: &str = "postretro-sdk";
/// The tool's binary in a bundle's `bin/`; the tool's `TOOL_STEM`, pinned by a
/// test below.
const TOOL_STEM: &str = "postretro";
/// The level compiler in a bundle's `bin/`; the tool's `Helper::PrlBuild`
/// stem, pinned by a test below.
const PRL_BUILD_STEM: &str = "prl-build";
/// The engine a payload gets, in a bundle's `bin/`; the tool's
/// `RELEASE_ENGINE_STEM`, pinned by a test below.
const RELEASE_ENGINE_STEM: &str = "postretro-engine-release";

pub(crate) fn run(args: Vec<OsString>) -> Result<i32, String> {
    if let Some(extra) = args.first() {
        return Err(format!(
            "sdk-check takes no arguments, got `{}`\n\nUsage: cargo run -p xtask -- sdk-check",
            extra.to_string_lossy()
        ));
    }
    let started = Instant::now();

    println!("sdk-check 1/8: build the SDK bundle (sdk-dist)");
    let code = dist::sdk_dist(Vec::new())?;
    if code != 0 {
        return Err(format!("sdk-check: sdk-dist exited with {code}"));
    }
    let bundle = workspace_root()?.join("dist").join(SDK_BUNDLE_NAME);

    let scratch = scratch_root()?;
    match check_outside_repository(&bundle, &scratch) {
        Ok(()) => {
            fs::remove_dir_all(&scratch)
                .map_err(|error| format!("sdk-check: remove {}: {error}", scratch.display()))?;
            println!(
                "sdk-check passed in {:.0?}; removed {}",
                started.elapsed(),
                scratch.display()
            );
            Ok(0)
        }
        Err(error) => {
            eprintln!("sdk-check: kept {} for inspection", scratch.display());
            Err(error)
        }
    }
}

/// The bundle's own tool, run from `project_root` as a recipient would.
fn bundle_tool(tool: &Path, project_root: &Path, verb: &str) -> Command {
    let mut command = bundle_command(tool, project_root);
    command.arg(verb);
    command
}

/// Any bundle binary, run from `project_root` as a recipient would.
fn bundle_command(program: &Path, project_root: &Path) -> Command {
    let mut command = Command::new(program);
    command.current_dir(project_root);
    // A recipient's shell has no cargo in it. Nothing the tool reads should
    // come from this process's cargo environment, so none of it is inherited.
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(|key| key.starts_with("CARGO")) {
            command.env_remove(key);
        }
    }
    command
}

/// Steps 2 through 8, all inside `scratch`, which the caller keeps on failure.
fn check_outside_repository(bundle: &Path, scratch: &Path) -> Result<(), String> {
    println!("sdk-check 2/8: copy the bundle to {}", scratch.display());
    let installed = scratch.join(SDK_BUNDLE_NAME);
    copy_tree(bundle, &installed)?;

    println!("sdk-check 3/8: create an external project from the bundle's starter");
    let project_root = scratch.join(project::PACKAGE);
    project::create(&installed, &project_root)?;
    project::check_agent_guides(&installed, &project_root)?;
    let tool = installed.join("bin").join(binary_name(TOOL_STEM));
    run_checked(
        &mut bundle_tool(&tool, &project_root, "types"),
        "sdk-check: bundle postretro types",
    )?;
    project::check_editor_types(&project_root)?;

    println!(
        "sdk-check 4/8: bake the fixture level with bin/prl-build and boot it with \
         bin/postretro run --headless"
    );
    headless::bake_fixture(&installed, &project_root)?;
    let report = headless::boot(&tool, &project_root)?;
    println!(
        "  headless run passed: {} entity records, player standing at {:?}",
        report.entities, report.player
    );

    println!(
        "sdk-check 5/8: capture the fixture level from a scripted run, which the release engine \
         must refuse"
    );
    let release_engine = installed.join("bin").join(binary_name(RELEASE_ENGINE_STEM));
    match capture::check(&tool, &release_engine, &project_root)? {
        CaptureOutcome::Captured => println!("  capture run passed: PNGs and dump written"),
        CaptureOutcome::Skipped(refusal) => println!(
            "  capture run SKIPPED: this machine cannot draw, so this pass proves no drawing. The \
             release engine's refusal passed. The engine said:\n  {refusal}"
        ),
    }

    println!(
        "sdk-check 6/8: record a scripted run, as a contact sheet with no ffmpeg to be found and \
         as an MP4 with one"
    );
    match video::check(&tool, &project_root)? {
        VideoOutcome::Recorded => println!("  video run passed: contact sheet and MP4 written"),
        VideoOutcome::Skipped(refusal) => println!(
            "  video run SKIPPED: this machine cannot draw, so this pass proves no drawing. The \
             refusal of an MP4 without ffmpeg passed. The engine said:\n  {refusal}"
        ),
        VideoOutcome::SheetAlone(refusal) => println!(
            "  MP4 SKIPPED: no ffmpeg to use; set POSTRETRO_REQUIRE_GPU to fail instead. The \
             contact sheet passed. The engine said:\n  {refusal}"
        ),
    }

    println!("sdk-check 7/8: bin/postretro dist in the project");
    run_checked(
        &mut bundle_tool(&tool, &project_root, "dist"),
        "sdk-check: bundle postretro dist",
    )?;

    println!("sdk-check 8/8: verify the payload");
    let payload = project_root.join("dist").join(project::PACKAGE);
    verify_payload(
        &payload,
        &ExpectedPayload {
            package: project::PACKAGE,
            mod_name: project::MOD,
            levels: &[project::LEVEL],
        },
    )
    .map_err(|problems| {
        format!(
            "sdk-check: payload {} is incomplete:\n  {}",
            payload.display(),
            problems.join("\n  ")
        )
    })
}

/// A fresh directory under the system temp dir, proven to sit under no
/// repository or project: a `Cargo.toml` or `postretro.toml` above it would
/// let the check pass on something a recipient does not have.
fn scratch_root() -> Result<PathBuf, String> {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("sdk-check: read the clock: {error}"))?
        .as_nanos();
    let temp = std::env::temp_dir();
    let temp = fs::canonicalize(&temp)
        .map_err(|error| format!("sdk-check: resolve {}: {error}", temp.display()))?;
    if let Some(marker) = enclosing_marker(&temp) {
        return Err(format!(
            "sdk-check: the temp directory sits under {}; point TMPDIR outside any \
             repository or project",
            marker.display()
        ));
    }
    let scratch = temp.join(format!(
        "postretro-sdk-check-{}-{nonce}",
        std::process::id()
    ));
    fs::create_dir(&scratch)
        .map_err(|error| format!("sdk-check: create {}: {error}", scratch.display()))?;
    Ok(scratch)
}

/// The nearest `Cargo.toml` or `postretro.toml` at or above `path`.
fn enclosing_marker(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .flat_map(|ancestor| ["Cargo.toml", "postretro.toml"].map(|name| ancestor.join(name)))
        .find(|marker| marker.exists())
}

/// Copy a directory tree, keeping each file's permissions so the bundle's
/// binaries stay executable. A bundle holds no symlinks; one is refused
/// rather than followed out of the tree.
fn copy_tree(source: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination)
        .map_err(|error| format!("create {}: {error}", destination.display()))?;
    let entries =
        fs::read_dir(source).map_err(|error| format!("read {}: {error}", source.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("read {}: {error}", source.display()))?;
        let from = entry.path();
        let to = destination.join(entry.file_name());
        let kind = entry
            .file_type()
            .map_err(|error| format!("inspect {}: {error}", from.display()))?;
        if kind.is_dir() {
            copy_tree(&from, &to)?;
        } else if kind.is_file() {
            fs::copy(&from, &to)
                .map_err(|error| format!("copy {} to {}: {error}", from.display(), to.display()))?;
        } else {
            return Err(format!("refuse to copy non-file {}", from.display()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names this crate shares with the tool, pinned by the tool's source
    /// text: a rename there must reach here.
    #[test]
    fn shared_names_match_the_tools_declarations() {
        let root = workspace_root().expect("workspace root");
        let read = |path: &str| fs::read_to_string(root.join(path)).expect(path);
        assert!(read("crates/tool/src/sdk_dist/mod.rs").contains(&format!(
            "pub(crate) const SDK_BUNDLE_NAME: &str = \"{SDK_BUNDLE_NAME}\";"
        )));
        assert!(read("crates/tool/src/dist/payload.rs").contains(&format!(
            "pub(crate) const MARKER_NAME: &str = \"{}\";",
            verify::MARKER_NAME
        )));
        let binaries = read("crates/tool/src/binaries.rs");
        assert!(binaries.contains(&format!(
            "pub(crate) const ENGINE_STEM: &str = \"{}\";",
            verify::ENGINE_STEM
        )));
        assert!(binaries.contains(&format!(
            "pub(crate) const TOOL_STEM: &str = \"{TOOL_STEM}\";"
        )));
        assert!(binaries.contains(&format!(
            "pub(crate) const RELEASE_ENGINE_STEM: &str = \"{RELEASE_ENGINE_STEM}\";"
        )));
        assert!(binaries.contains(&format!("Self::PrlBuild => &[\"{PRL_BUILD_STEM}\"],")));
        assert!(
            read("crates/tool/src/script_types.rs").contains(&format!(
                "pub(crate) const TYPES_DIR: &str = \"{}\";",
                crate::PROJECT_TYPES_DIR
            )),
            "xtask run's project types folder must be the one `postretro run` writes"
        );
        assert!(
            read("crates/tool/src/script_types.rs").contains(&format!(
                "pub(crate) const DECLARATIONS: [&str; 2] = {:?};",
                crate::PROJECT_DECLARATIONS
            )),
            "xtask run must copy the declaration files `postretro run` copies"
        );
    }

    #[test]
    fn the_workspace_is_inside_its_own_repository_marker() {
        let root = workspace_root().expect("workspace root");
        assert_eq!(
            enclosing_marker(&root.join("crates/xtask")),
            Some(root.join("crates/xtask/Cargo.toml"))
        );
    }

    #[test]
    fn a_tree_with_no_marker_above_it_has_none() {
        assert_eq!(enclosing_marker(Path::new("/")), None);
    }
}
