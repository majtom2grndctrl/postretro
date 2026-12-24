// Shared plumbing for the GPU capture integration tests: the workspace root,
// dev maps compiled beside their source, and the capture child process.
// See: context/lib/rendering_pipeline.md §7.8

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use image::RgbaImage;

pub(super) fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("postretro crate must be two levels below the workspace root")
        .to_path_buf()
}

/// Compile `content/dev/maps/<map_name>.map` with `prl-build` into a temporary
/// PRL beside its source. The path deletes itself on drop, even when an
/// assertion fails.
///
/// Keep the compiled PRL directly under content/dev/maps. Capture derives
/// content/dev, then <workspace>/baked/materials, from this standard layout.
/// Compiling into the generic temp directory makes that derivation point at
/// the wrong tree and silently replaces materials with placeholders — a
/// specular slot, for one, turns black.
pub(super) fn compile_dev_map(workspace: &Path, map_name: &str) -> tempfile::TempPath {
    compile_dev_map_with(workspace, map_name, &[])
}

/// [`compile_dev_map`] with `--whole-load-sh`, so the five whole-load SH
/// sections keep their bodies. A map needs it when a capture loads it with
/// `POSTRETRO_SH_STREAMING=off`, or when the test decodes one of those
/// sections whole.
// Shared by several test binaries, each using part of it.
#[allow(dead_code)]
pub(super) fn compile_dev_map_whole_load_sh(
    workspace: &Path,
    map_name: &str,
) -> tempfile::TempPath {
    compile_dev_map_with(workspace, map_name, &["--whole-load-sh"])
}

/// [`compile_dev_map`] with `flags` passed to `prl-build`, e.g. `--release`.
pub(super) fn compile_dev_map_with(
    workspace: &Path,
    map_name: &str,
    flags: &[&str],
) -> tempfile::TempPath {
    compile_dev_map_by(prl_build(), workspace, map_name, flags)
}

/// A launch of this checkout's `prl-build`, its own arguments still to come.
pub(super) fn prl_build() -> Command {
    let mut cargo = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cargo
        .args(["run", "--quiet", "-p", "postretro-level-compiler"])
        .args(["--bin", "prl-build", "--"]);
    cargo
}

/// [`compile_dev_map_with`] through a prebuilt `prl-build` at `compiler`, e.g.
/// another commit's, run from this checkout on this checkout's map.
// Only the mover capture rows compare against another compiler; the other
// targets that share this module would otherwise warn on it.
#[allow(dead_code)]
pub(super) fn compile_dev_map_using(
    compiler: &Path,
    workspace: &Path,
    map_name: &str,
    flags: &[&str],
) -> tempfile::TempPath {
    compile_dev_map_by(Command::new(compiler), workspace, map_name, flags)
}

/// Runs `compile`, a `prl-build` launch with any leading arguments set, on
/// `map_name`'s source.
fn compile_dev_map_by(
    compile: Command,
    workspace: &Path,
    map_name: &str,
    flags: &[&str],
) -> tempfile::TempPath {
    let source_map = workspace.join(format!("content/dev/maps/{map_name}.map"));
    assert!(
        source_map.is_file(),
        "capture source map missing: {}",
        source_map.display()
    );
    let map = tempfile::Builder::new()
        .prefix(&format!(".{map_name}-"))
        .suffix(".prl")
        .tempfile_in(workspace.join("content/dev/maps"))
        .expect("reserve capture PRL path in content/dev/maps")
        .into_temp_path();
    run_prl_build(compile, workspace, &source_map, &map, flags);
    map
}

/// Runs `compile`, as [`compile_dev_map_by`] takes it, on the map at `source`,
/// and fails unless it writes `output`.
pub(super) fn run_prl_build(
    mut compile: Command,
    workspace: &Path,
    source: &Path,
    output: &Path,
    flags: &[&str],
) {
    let compile = compile
        .arg(source)
        .arg("-o")
        .arg(output)
        .arg("--no-tui")
        .args(flags)
        // The lightmap reach cull's verify mode, on in every test bake. Keep
        // this literal in sync with `REACH_VERIFY_ENV` in level-compiler's
        // `tests/prl_build_support/mod.rs` and with `reach_verify.rs`; a
        // different crate cannot share the constant.
        .env("POSTRETRO_LIGHTMAP_REACH_VERIFY", "1")
        .current_dir(workspace)
        .output()
        .expect("launch prl-build");
    assert!(
        compile.status.success(),
        "`{}` compile failed\nstdout:\n{}\nstderr:\n{}",
        source.display(),
        String::from_utf8_lossy(&compile.stdout),
        String::from_utf8_lossy(&compile.stderr),
    );
}

/// Compile `content/dev/start-script.ts`, once per test binary, before a
/// headless run of that mod. A debug engine recompiles it on every run. A release
/// engine runs the `start-script.js` it finds, which git ignores: missing from a
/// fresh checkout, and out of date after an edit.
#[cfg(not(debug_assertions))]
#[allow(dead_code)]
pub(super) fn compile_dev_start_script(workspace: &Path) {
    static COMPILED: std::sync::Once = std::sync::Once::new();
    COMPILED.call_once(|| {
        let compile = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args(["run", "--quiet", "-p", "postretro-script-compiler"])
            .args(["--bin", "scripts-build", "--"])
            .args(["--in", "content/dev/start-script.ts"])
            .args(["--out", "content/dev/start-script.js"])
            .current_dir(workspace)
            .output()
            .expect("launch scripts-build");
        assert!(
            compile.status.success(),
            "dev start script compile failed\nstderr:\n{}",
            String::from_utf8_lossy(&compile.stderr),
        );
    });
}

/// The capture child for `scene_path`, run from the workspace root.
///
/// Static capture accepts streamed SH (ids 49/50, which `prl-build` emits for
/// dev maps) only in the deterministic `sync-proof` mode. A PRL without id 50
/// ignores the variable, so every capture sets it rather than relying on the
/// caller's environment.
pub(super) fn capture_command(workspace: &Path, scene_path: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_postretro-engine"));
    command
        .arg("--capture")
        .arg(scene_path)
        .env("POSTRETRO_SH_STREAMING", "sync-proof")
        .current_dir(workspace);
    command
}

/// Runs a capture child to success. `None`, with a note, where the machine has
/// no adapter; a failure there instead under `POSTRETRO_REQUIRE_GPU`, so a pass
/// that must draw cannot succeed by skipping. Any other failure fails the test.
#[allow(dead_code)]
pub(super) fn run_or_skip_without_adapter(child: Command) -> Option<Output> {
    let result = output_or_skip_without_adapter(child)?;
    assert!(
        result.status.success(),
        "capture failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
    );
    Some(result)
}

/// As [`run_or_skip_without_adapter`], for a child that may fail for a reason
/// of its own.
#[allow(dead_code)]
pub(super) fn output_or_skip_without_adapter(mut child: Command) -> Option<Output> {
    let result = child.output().expect("launch postretro capture");
    let stderr = String::from_utf8_lossy(&result.stderr);
    if !result.status.success() && stderr.contains("frame capture requires a GPU adapter") {
        assert!(
            !gpu_required(),
            "POSTRETRO_REQUIRE_GPU is set but no GPU adapter is available\n{stderr}"
        );
        eprintln!("skipping capture: no GPU adapter available");
        return None;
    }
    Some(result)
}

/// Whether `POSTRETRO_REQUIRE_GPU` demands an adapter, read as the crates' own
/// GPU harnesses read it: any non-empty value other than `0`.
#[allow(dead_code)]
fn gpu_required() -> bool {
    std::env::var("POSTRETRO_REQUIRE_GPU").is_ok_and(|value| !value.is_empty() && value != "0")
}

pub(super) fn load_capture_rgba(path: &Path) -> RgbaImage {
    image::ImageReader::open(path)
        .unwrap_or_else(|err| panic!("open capture PNG {}: {err}", path.display()))
        .with_guessed_format()
        .expect("detect capture image format")
        .decode()
        .expect("decode capture PNG")
        .to_rgba8()
}
