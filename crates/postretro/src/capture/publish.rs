// Atomic publication of capture outputs: output path checks, unique
// sibling temporary files, the PNG write and the staged measurement report.
// See: context/lib/rendering_pipeline.md §7.8

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};

use crate::render::{CaptureAdapterIdentity, Renderer};

const MAX_UNIQUE_FILE_ATTEMPTS: usize = 1024;
static NEXT_UNIQUE_FILE_ID: AtomicU64 = AtomicU64::new(0);
/// Whether the platform's default file system opens `Shot.png` as `shot.png`.
const FOLDS_CASE: bool = cfg!(any(windows, target_os = "macos"));

/// Reject an output that resolves to either capture input. Existing paths are
/// canonicalized, so relative, absolute, and symlink spellings compare by the
/// file they name rather than by their source text.
pub(super) fn reject_output_source_aliases(output: &Path, map: &Path, scene: &Path) -> Result<()> {
    for (label, source) in [("map", map), ("scene JSON", scene)] {
        reject_path_alias(output, source, &format!("capture {label}"))?;
    }
    Ok(())
}

pub(crate) fn reject_path_alias(output: &Path, source: &Path, source_label: &str) -> Result<()> {
    if path_alias_key(output)? == path_alias_key(source)? {
        bail!(
            "output path must not alias the {source_label}: `{}`",
            output.display()
        );
    }
    Ok(())
}

/// One key per file, whatever the spelling, for a file that may not exist yet.
/// Only for comparing: folding may leave a path that opens nothing.
pub(crate) fn path_alias_key(path: &Path) -> Result<PathBuf> {
    Ok(fold_case(resolved_path(path)?, FOLDS_CASE))
}

/// Uppercase, as NTFS compares names. It folds by letter alone, where
/// `to_lowercase` gives a sigma two forms by its place in the word.
fn fold_case(path: PathBuf, folds: bool) -> PathBuf {
    if folds {
        path.to_string_lossy().to_uppercase().into()
    } else {
        path
    }
}

fn resolved_path(path: &Path) -> Result<PathBuf> {
    if let Some(target) = canonical_target(path)? {
        return Ok(target);
    }
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .context("failed to resolve current directory for capture paths")?
            .join(path)
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    // A missing intermediate component (for example, `nested/..`) can make the
    // initial canonicalization fail even when the normalized path names an
    // existing source. Canonicalize that result when possible so it compares
    // consistently with source paths.
    Ok(canonical_target(&normalized)?.unwrap_or(normalized))
}

/// The canonical path of the file `path` names, or, while that file does not
/// exist, of its folder with the file's name: a symlinked folder is one more
/// spelling. `None` when the folder is missing too.
fn canonical_target(path: &Path) -> Result<Option<PathBuf>> {
    let canonicalize = |target: &Path| match fs::canonicalize(target) {
        Ok(canonical) => Ok(Some(canonical)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("failed to resolve `{}`", path.display())),
    };
    if let Some(canonical) = canonicalize(path)? {
        return Ok(Some(canonical));
    }
    let Some(name) = path.file_name() else {
        return Ok(None);
    };
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Ok(canonicalize(parent)?.map(|folder| folder.join(name)))
}

/// Verify the atomic publication operations before renderer initialization.
/// Existing targets must be regular files; the parent must support sibling
/// creation and replacement rename.
pub(crate) fn preflight_output_path(output: &Path) -> Result<()> {
    if output.as_os_str().is_empty() {
        bail!("output path is empty");
    }
    // `shots/` and `shots/.` pass every check below while no such folder
    // exists, then fail the final rename.
    let names_file = output.file_name().is_some_and(|name| {
        output
            .as_os_str()
            .as_encoded_bytes()
            .ends_with(name.as_encoded_bytes())
    });
    if !names_file {
        bail!("output path names a folder: `{}`", output.display());
    }
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent_metadata = fs::metadata(parent)
        .with_context(|| format!("output parent does not exist: `{}`", parent.display()))?;
    if !parent_metadata.is_dir() {
        bail!("output parent is not a directory: `{}`", parent.display());
    }

    let output_exists = match fs::symlink_metadata(output) {
        Ok(metadata) if !metadata.file_type().is_file() => {
            bail!("output path is not a regular file: `{}`", output.display());
        }
        Ok(_) => true,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
        Err(err) => {
            return Err(err)
                .with_context(|| format!("failed to inspect output `{}`", output.display()));
        }
    };
    probe_atomic_publication(parent, output, output_exists)?;
    Ok(())
}

fn probe_atomic_publication(parent: &Path, output: &Path, replacing: bool) -> Result<()> {
    let mut source = create_unique_sibling_file(parent, "write-probe-source")
        .with_context(|| format!("output parent is not writable: `{}`", parent.display()))?;
    let mut destination = create_unique_sibling_file(parent, "write-probe-destination")
        .with_context(|| format!("output parent is not writable: `{}`", parent.display()))?;
    source
        .file_mut()
        .write_all(&[0])
        .with_context(|| format!("output parent is not writable: `{}`", parent.display()))?;
    source.close();
    destination.close();
    if !replacing {
        fs::remove_file(destination.path())
            .with_context(|| format!("output parent is not writable: `{}`", parent.display()))?;
    }

    fs::rename(source.path(), destination.path()).with_context(|| {
        format!(
            "output parent does not support atomic publication beside `{}`",
            output.display()
        )
    })?;
    source.persist();
    fs::remove_file(destination.path()).with_context(|| {
        format!(
            "failed to remove output publication probe `{}`",
            destination.path().display()
        )
    })?;
    destination.persist();
    Ok(())
}

/// Writes `rgba`, which `renderer` drew, as the capture at `output`. Refuses a
/// picture that lacks content the renderer had to leave out.
pub(crate) fn publish_capture(
    output: &Path,
    rgba: &[u8],
    [width, height]: [u32; 2],
    renderer: &Renderer,
) -> Result<()> {
    require_whole_level(renderer)?;
    write_capture_png(
        output,
        rgba,
        width,
        height,
        renderer.capture_adapter_identity(),
    )
}

/// Fails, naming the content, where `renderer` had to leave some out.
pub(crate) fn require_whole_level(renderer: &Renderer) -> Result<()> {
    refuse_incomplete(&renderer.withheld_content())
}

fn refuse_incomplete(withheld: &[&str]) -> Result<()> {
    if withheld.is_empty() {
        return Ok(());
    }
    bail!(
        "the renderer left out part of the level, so the picture would lack: {}; \
         the error log says why",
        withheld.join(", ")
    )
}

fn encode_png(
    file: &mut fs::File,
    rgba: &[u8],
    width: u32,
    height: u32,
    adapter: &CaptureAdapterIdentity,
) -> Result<(), png::EncodingError> {
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::Filter::Adaptive);
    for (key, value) in adapter_text(adapter) {
        encoder.add_itxt_chunk(key.to_string(), value.to_string())?;
    }
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()
}

/// Says on stderr that a software driver draws the captures. The log's default
/// filter hides the renderer's adapter line, and a caller that takes the times
/// or the last bit of colour for a GPU's needs to know.
pub(crate) fn note_software_adapter(adapter: &CaptureAdapterIdentity) {
    if adapter.software {
        eprintln!(
            "[Capture] drawing in software on {} ({}): times and exact pixels differ from a GPU's",
            adapter.name, adapter.driver
        );
    }
}

/// The text keys a capture PNG names its adapter under. Adapters round
/// differently and a software one is no GPU, so a picture says what drew it.
/// See: context/lib/rendering_pipeline.md §7.8
fn adapter_text(adapter: &CaptureAdapterIdentity) -> [(&'static str, &str); 4] {
    [
        ("postretro.adapter", &adapter.name),
        ("postretro.backend", &adapter.backend),
        ("postretro.device_type", &adapter.device_type),
        ("postretro.driver", &adapter.driver),
    ]
}

/// Encode the complete PNG into a sibling file, then atomically replace the
/// requested output. The sibling placement makes the rename atomic and keeps
/// a failed encode from truncating an existing capture.
fn write_capture_png(
    output: &Path,
    rgba: &[u8],
    width: u32,
    height: u32,
    adapter: &CaptureAdapterIdentity,
) -> Result<()> {
    stage_capture_png(output, rgba, [width, height], adapter)?.publish(output)
}

/// The complete PNG for `output`, beside it and not yet under its name.
pub(crate) fn stage_capture_png(
    output: &Path,
    rgba: &[u8],
    [width, height]: [u32; 2],
    adapter: &CaptureAdapterIdentity,
) -> Result<CaptureTempFile> {
    let mut temporary = create_capture_temp_file(output)?;
    let temporary_path = temporary.path().to_owned();
    {
        let file = temporary.file_mut();
        encode_png(&mut *file, rgba, width, height, adapter)
            .with_context(|| format!("failed to encode capture PNG `{}`", output.display()))?;
        file.flush().with_context(|| {
            format!("failed to flush capture PNG `{}`", temporary_path.display())
        })?;
        file.sync_all().with_context(|| {
            format!("failed to sync capture PNG `{}`", temporary_path.display())
        })?;
    }
    temporary.close();
    Ok(temporary)
}

/// Serialize the completed report beside its final path but keep it unnamed
/// until the final PNG has published. `CaptureTempFile::Drop` removes this
/// staged sibling on any later capture or PNG error.
pub(super) fn stage_measurement_report(
    output: &Path,
    report: &impl serde::Serialize,
) -> Result<CaptureTempFile> {
    let mut temporary = create_capture_temp_file(output)?;
    let temporary_path = temporary.path().to_owned();
    {
        let file = temporary.file_mut();
        serde_json::to_writer_pretty(&mut *file, report).with_context(|| {
            format!("failed to encode measurement report `{}`", output.display())
        })?;
        file.write_all(b"\n").with_context(|| {
            format!(
                "failed to finalize measurement report `{}`",
                temporary_path.display()
            )
        })?;
        file.flush().with_context(|| {
            format!(
                "failed to flush measurement report `{}`",
                temporary_path.display()
            )
        })?;
        file.sync_all().with_context(|| {
            format!(
                "failed to sync measurement report `{}`",
                temporary_path.display()
            )
        })?;
    }
    temporary.close();
    Ok(temporary)
}

pub(super) fn publish_staged_measurement_report(
    mut temporary: CaptureTempFile,
    output: &Path,
) -> Result<()> {
    temporary.close();
    fs::rename(temporary.path(), output).with_context(|| {
        format!(
            "failed to finalize measurement report `{}`",
            output.display()
        )
    })?;
    temporary.persist();
    Ok(())
}

/// A newly-created capture file that removes itself unless it is renamed into
/// place successfully.
pub(crate) struct CaptureTempFile {
    path: Option<PathBuf>,
    file: Option<File>,
}

impl CaptureTempFile {
    /// An empty file beside `output`, closed, for another program to fill.
    #[cfg(feature = "observability")]
    pub(crate) fn beside(output: &Path) -> Result<Self> {
        let mut file = create_capture_temp_file(output)?;
        file.close();
        Ok(file)
    }

    /// Puts the finished file at `output`, over what was there.
    pub(crate) fn publish(mut self, output: &Path) -> Result<()> {
        self.close();
        fs::rename(self.path(), output)
            .with_context(|| format!("failed to finalize `{}`", output.display()))?;
        self.persist();
        Ok(())
    }

    pub(crate) fn path(&self) -> &Path {
        self.path
            .as_deref()
            .expect("temporary capture file path exists until persisted")
    }

    fn file_mut(&mut self) -> &mut File {
        self.file
            .as_mut()
            .expect("temporary capture file remains open until finalization")
    }

    fn close(&mut self) {
        drop(self.file.take());
    }

    /// Leaves the file to whoever holds its path now.
    pub(crate) fn persist(mut self) {
        self.path = None;
    }
}

impl Drop for CaptureTempFile {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn create_capture_temp_file(output: &Path) -> Result<CaptureTempFile> {
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    // Not the output's name: with one near the longest a file may have, this one
    // would be too long. The preflight makes files with longer labels.
    create_unique_sibling_file(parent, "output").with_context(|| {
        format!(
            "failed to create a temporary capture file beside `{}`",
            output.display()
        )
    })
}

fn create_unique_sibling_file(parent: &Path, label: &str) -> Result<CaptureTempFile> {
    for _ in 0..MAX_UNIQUE_FILE_ATTEMPTS {
        let path = unique_sibling_path(parent, label);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => {
                return Ok(CaptureTempFile {
                    path: Some(path),
                    file: Some(file),
                });
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => {
                return Err(err).with_context(|| format!("failed to create `{}`", path.display()));
            }
        }
    }
    bail!("could not create a unique file in `{}`", parent.display())
}

fn unique_sibling_path(parent: &Path, label: &str) -> PathBuf {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = NEXT_UNIQUE_FILE_ID.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".postretro-capture-{label}-{}-{timestamp:032x}-{sequence:016x}.tmp",
        std::process::id()
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn output_must_not_alias_map_or_scene_path() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let map = directory.path().join("level.prl");
        let scene = directory.path().join("scene.json");
        fs::write(&map, b"map").expect("map fixture");
        fs::write(&scene, b"scene").expect("scene fixture");

        let map_alias = directory.path().join("nested").join("..").join("level.prl");
        assert!(reject_output_source_aliases(&map_alias, &map, &scene).is_err());
        assert!(reject_output_source_aliases(&scene, &map, &scene).is_err());
        assert!(
            reject_output_source_aliases(&directory.path().join("new.png"), &map, &scene).is_ok()
        );
    }

    #[test]
    fn measurement_report_must_not_alias_scene_map_or_png_output() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let map = directory.path().join("level.prl");
        let scene = directory.path().join("scene.json");
        let png = directory.path().join("capture.png");
        fs::write(&map, b"map").expect("map fixture");
        fs::write(&scene, b"scene").expect("scene fixture");

        assert!(reject_output_source_aliases(&map, &map, &scene).is_err());
        assert!(reject_output_source_aliases(&scene, &map, &scene).is_err());
        assert!(reject_path_alias(&png, &png, "capture PNG output").is_err());
        assert!(
            reject_path_alias(
                &directory.path().join("measurement.json"),
                &png,
                "capture PNG output"
            )
            .is_ok()
        );
    }

    #[cfg(unix)]
    #[test]
    fn output_symlink_alias_and_non_regular_target_are_rejected() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().expect("temporary directory");
        let map = directory.path().join("level.prl");
        let scene = directory.path().join("scene.json");
        let output = directory.path().join("capture.png");
        fs::write(&map, b"map").expect("map fixture");
        fs::write(&scene, b"scene").expect("scene fixture");
        symlink(&map, &output).expect("output symlink");

        assert!(reject_output_source_aliases(&output, &map, &scene).is_err());
        assert!(preflight_output_path(&output).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_new_output_has_one_alias_key_through_a_symlinked_folder() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().expect("temporary directory");
        let shots = directory.path().join("shots");
        let link = directory.path().join("link");
        fs::create_dir(&shots).expect("output folder");
        symlink(&shots, &link).expect("folder symlink");

        let key = path_alias_key(&shots.join("a.png")).expect("a new file has a key");
        assert_eq!(path_alias_key(&link.join("a.png")).unwrap(), key);
        assert_ne!(path_alias_key(&link.join("b.png")).unwrap(), key);
    }

    #[test]
    fn alias_keys_fold_letter_case_only_where_the_file_system_does() {
        let fold = |path: &str, folds| fold_case(PathBuf::from(path), folds);
        assert_eq!(fold("Shots/A.png", true), fold("shots/a.PNG", true));
        assert_eq!(fold("ΟΔΟΣ.png", true), fold("οδος.png", true));
        assert_ne!(fold("shots/a.png", true), fold("shots/b.png", true));
        assert_ne!(fold("Shots/A.png", false), fold("shots/a.PNG", false));
        assert_eq!(fold("Shots/A.png", false), PathBuf::from("Shots/A.png"));
    }

    #[test]
    fn output_preflight_exercises_atomic_publication_without_leaking_probes() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let output = directory.path().join("capture.png");

        preflight_output_path(&output).expect("new output preflight");
        assert_eq!(
            fs::read_dir(directory.path()).expect("directory").count(),
            0
        );

        fs::write(&output, b"existing").expect("existing output");
        preflight_output_path(&output).expect("replacement output preflight");
        assert_eq!(
            fs::read(&output).expect("existing output intact"),
            b"existing"
        );
        assert_eq!(
            fs::read_dir(directory.path()).expect("directory").count(),
            1
        );
    }

    #[test]
    fn staged_measurement_report_preserves_prior_report_until_final_publication() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let report = directory.path().join("measurement.json");
        fs::write(&report, b"prior successful report").expect("prior report");

        let staged = stage_measurement_report(&report, &serde_json::json!({ "run": "new" }))
            .expect("stage replacement report");
        assert_eq!(
            fs::read(&report).expect("prior report stays visible"),
            b"prior successful report"
        );
        drop(staged);
        assert_eq!(
            fs::read(&report).expect("prior report stays visible after staged failure"),
            b"prior successful report"
        );

        let staged = stage_measurement_report(&report, &serde_json::json!({ "run": "new" }))
            .expect("stage replacement report");
        publish_staged_measurement_report(staged, &report).expect("publish report last");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(&report).expect("report"))
                .expect("published JSON")["run"],
            "new"
        );
    }

    #[test]
    fn unique_sibling_creation_is_not_limited_to_sixteen_candidates() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let files: Vec<_> = (0..64)
            .map(|_| create_unique_sibling_file(directory.path(), "collision-test").expect("file"))
            .collect();
        let paths: HashSet<_> = files.iter().map(|file| file.path().to_owned()).collect();
        assert_eq!(paths.len(), files.len());
        drop(files);
        assert_eq!(
            fs::read_dir(directory.path()).expect("directory").count(),
            0
        );
    }

    #[test]
    fn capture_png_replaces_existing_output_without_leaving_temp_file() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let output = directory.path().join("capture.png");
        fs::write(&output, b"old capture").expect("existing capture");

        write_capture_png(&output, &[1, 2, 3, 4], 1, 1, &adapter()).expect("write capture");

        let decoded = image::open(&output).expect("decode capture").to_rgba8();
        assert_eq!(decoded.as_raw(), &[1, 2, 3, 4]);
        assert_eq!(
            fs::read_dir(directory.path())
                .expect("read capture directory")
                .count(),
            1,
            "successful capture removes its temporary sibling"
        );
    }

    // Regression: the temporary name held the output's own and grew too long.
    #[test]
    fn an_output_with_the_longest_name_a_file_may_have_is_written() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let output = directory.path().join("a".repeat(251) + ".png");
        preflight_output_path(&output).expect("the name is legal");
        write_capture_png(&output, &[1, 2, 3, 4], 1, 1, &adapter()).expect("write capture");
        assert!(output.is_file());
    }

    // An adapter name is the driver's own text, so it need not be Latin-1.
    #[test]
    fn capture_png_names_the_adapter_that_drew_it() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let output = directory.path().join("capture.png");
        write_capture_png(&output, &[1, 2, 3, 4], 1, 1, &adapter()).expect("write capture");

        let file = std::io::BufReader::new(fs::File::open(&output).expect("open capture"));
        let reader = png::Decoder::new(file).read_info().expect("read header");
        let text: Vec<_> = reader
            .info()
            .utf8_text
            .iter()
            .map(|chunk| (chunk.keyword.as_str(), chunk.get_text().expect("text")))
            .collect();
        let expected = [
            ("postretro.adapter", "llvmpipe № 1"),
            ("postretro.backend", "Vulkan"),
            ("postretro.device_type", "Cpu"),
            ("postretro.driver", "llvmpipe Mesa 25.2.8"),
        ];
        assert_eq!(text, expected.map(|(key, value)| (key, value.to_string())));
    }

    #[test]
    fn a_picture_that_lacks_content_is_refused_by_name() {
        assert!(refuse_incomplete(&[]).is_ok());
        let refusal = refuse_incomplete(&["animated lightmaps", "baked indirect light"])
            .expect_err("content is missing")
            .to_string();
        assert!(
            refusal.contains("animated lightmaps, baked indirect light"),
            "{refusal}"
        );
    }

    // Through a real renderer: it withholds a sprite wider than the device
    // takes, and one that fits costs the picture nothing.
    #[test]
    fn content_past_a_device_limit_fails_the_capture_and_content_within_it_does_not() {
        let test = "content_past_a_device_limit_fails_the_capture_and_content_within_it_does_not";
        let directory = tempfile::tempdir().expect("temporary directory");
        for (width, fits) in [(64, true), (9000, false)] {
            let Some(mut renderer) =
                crate::level_load::test_support::offscreen_renderer_or_skip(test)
            else {
                return;
            };
            image::RgbaImage::new(width, 1)
                .save(directory.path().join("sprite.png"))
                .expect("write sprite");
            renderer.register_smoke_collection(
                "sprite",
                "sprite.png",
                directory.path(),
                directory.path(),
                crate::render::SpriteCollectionRegistration {
                    baked_sidecar_eligible: false,
                    spec_intensity: 0.0,
                    spec_exponent: 16.0,
                    lifetime: 1.0,
                    emissive: 0.0,
                },
            );
            let output = directory.path().join(format!("{width}.png"));
            let published = publish_capture(&output, &[1, 2, 3, 4], [1, 1], &renderer);
            assert_eq!(output.exists(), fits);
            if fits {
                published.expect("nothing is missing");
            } else {
                let refusal = published.expect_err("the sprite is missing").to_string();
                assert!(refusal.contains("sprite images"), "{refusal}");
            }
        }
    }

    fn adapter() -> CaptureAdapterIdentity {
        CaptureAdapterIdentity {
            name: "llvmpipe № 1".into(),
            backend: "Vulkan".into(),
            device_type: "Cpu".into(),
            driver: "llvmpipe Mesa 25.2.8".into(),
            software: true,
        }
    }
}
