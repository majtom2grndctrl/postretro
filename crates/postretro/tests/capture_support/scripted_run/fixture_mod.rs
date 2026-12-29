// One fixture map in its own copy of the fixture mod, and the runs played on it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use super::runspec::{Camera, Frame, Mode, Run, View};
use super::sheet::Sheet;
use super::shot::Shot;
use super::video::{Recorded, Take};
use crate::support::{
    capture_command, output_or_skip_without_adapter, prl_build, run_or_skip_without_adapter,
    run_prl_build, workspace_root,
};

/// What steers streaming in play.
pub(crate) const STREAMING_VARIABLES: [&str; 4] = [
    "POSTRETRO_SH_STREAMING",
    "POSTRETRO_LIGHTMAP_STREAMING",
    "POSTRETRO_REFLECTION_PROBE_STREAMING",
    "POSTRETRO_PLAY_DRAIN_CAP_MIB",
];

/// One fixture map baked inside its own copy of the fixture mod. The layout is
/// a project's, `<root>/content/<mod>/maps`, so the engine finds the materials
/// in `<root>/baked` with no flag.
pub(crate) struct FixtureMod {
    root: tempfile::TempDir,
    map: PathBuf,
}

impl FixtureMod {
    /// Assembles the mod and bakes `content/dev/maps/<map_name>.map` in it.
    pub(crate) fn bake(map_name: &str) -> Self {
        Self::bake_with(map_name, &[], |_| {})
    }

    /// As [`Self::bake`], a map whose `sky/rooftop` faces wear the dev mod's sky.
    pub(crate) fn bake_under_sky(map_name: &str) -> Self {
        // The bake runs the sky's script through its neighbour.
        postretro_test_built_binary::built_binary("scripts-build");
        Self::bake_with(map_name, &[], |mod_root| {
            let dev = workspace_root().join("content/dev");
            for part in ["skies", "textures/skies", "textures/sky"] {
                copy_tree(&dev.join(part), &mod_root.join(part));
            }
            fs::copy(dev.join("skies.ts"), mod_root.join("skies.ts")).expect("copy the skies");
            // Which faces wear it.
            let worn = "crates/postretro/tests/fixtures/scripted-run-sky";
            copy_tree(&workspace_root().join(worn), mod_root);
        })
    }

    /// As [`Self::bake`], for a test that also loads the level whole, with
    /// [`Self::all_resident`]. Its runs stream as any other's.
    pub(crate) fn bake_loadable_whole(map_name: &str) -> Self {
        Self::bake_with(map_name, &["--whole-load-sh"], |_| {})
    }

    /// `add` puts in the mod's folder what this map wants beside the rest.
    fn bake_with(map_name: &str, flags: &[&str], add: impl FnOnce(&Path)) -> Self {
        let workspace = workspace_root();
        let dev = workspace.join("content/dev");
        let root = tempfile::tempdir().expect("create the fixture project");
        let mod_root = root.path().join("content/scripted-run-mod");
        copy_tree(
            &workspace.join("crates/postretro/tests/fixtures/scripted-run-mod"),
            &mod_root,
        );
        for part in [
            "scripts/scripted-run",
            "models/scripted-run",
            "textures/scripted-run",
            "textures/scripted_run_green",
            "textures/scripted_run_blue",
        ] {
            copy_tree(&dev.join(part), &mod_root.join(part));
        }
        add(&mod_root);
        let maps = mod_root.join("maps");
        fs::create_dir_all(&maps).expect("create the maps folder");
        let source = maps.join(format!("{map_name}.map"));
        fs::copy(dev.join(format!("maps/{map_name}.map")), &source).expect("copy the fixture map");
        let map = maps.join(format!("{map_name}.prl"));

        let mut compile = prl_build();
        compile.arg("--baked-root").arg(root.path().join("baked"));
        run_prl_build(compile, &workspace, &source, &map, flags);
        Self { root, map }
    }

    /// Replaces what the mod leaves to each test.
    pub(crate) fn set_variant(&self, variant: Variant<'_>) {
        let Variant {
            render,
            player_armed,
            weapon_feel,
            weapon_clips,
        } = variant;
        let source = self
            .root
            .path()
            .join("content/scripted-run-mod/scripts/scripted-run/variant.luau");
        fs::write(
            source,
            format!(
                "--!strict\nreturn {{ render = {render}, playerArmed = {player_armed}, \
                 weaponFeel = {weapon_feel}, weaponClips = {weapon_clips} }}\n"
            ),
        )
        .expect("write the mod variant");
    }

    /// The baked map.
    pub(crate) fn map(&self) -> &Path {
        &self.map
    }

    /// The document of a batch run: `run` without its `capture` section.
    pub(crate) fn batch(&self, run: &Run) -> Value {
        let folder = tempfile::tempdir().expect("create the run's folder");
        let output = self
            .command(run, folder.path(), None)
            .output()
            .expect("launch the batch run");
        assert!(
            output.status.success(),
            "batch run failed\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).expect("stdout is one JSON document")
    }

    /// Plays `run` and collects what it wrote. `None` without an adapter.
    pub(crate) fn capture(&self, run: &Run) -> Option<Captured> {
        let folder = tempfile::tempdir().expect("create the run's folder");
        let outputs = run.outputs(folder.path());
        let played = run_or_skip_without_adapter(self.command(run, folder.path(), Some(&outputs)))?;
        let shots = run
            .frames
            .iter()
            .zip(&outputs)
            .map(|(frame, path)| Shot::read(*frame, path))
            .collect();
        Some(Captured {
            document: serde_json::from_slice(&played.stdout).expect("stdout is one JSON document"),
            dump: played.stdout,
            stderr: String::from_utf8_lossy(&played.stderr).into_owned(),
            shots,
        })
    }

    /// Plays `run`, which must be in isolated mode, then once per capture with
    /// that capture alone, and fails unless each PNG has the same bytes both
    /// times. Returns the whole run.
    pub(crate) fn capture_isolated(&self, run: &Run) -> Option<Captured> {
        assert_eq!(run.mode, Mode::Isolated);
        let whole = self.capture(run)?;
        for (index, shot) in whole.shots.iter().enumerate() {
            let mut alone = run.clone();
            alone.frames = vec![shot.frame];
            let alone = self.capture(&alone).expect("the first run's adapter");
            assert!(
                shot.png == alone.shots[0].png,
                "capture {index}, at tick {} from {:?}, has other bytes alone",
                shot.frame.tick,
                shot.frame.view
            );
        }
        Some(whole)
    }

    /// Plays `run`, which must fail. A video's goes to the stand-in encoder.
    /// `None` without an adapter.
    pub(crate) fn failure(&self, run: &Run) -> Option<Failure> {
        let folder = tempfile::tempdir().expect("create the run's folder");
        self.failure_in(folder.path(), run)
    }

    /// As [`Self::failure`], writing to `folder`, whatever it holds.
    pub(crate) fn failure_in(&self, folder: &Path, run: &Run) -> Option<Failure> {
        let outputs = run.outputs(folder);
        let mut command = self.command(run, folder, Some(&outputs));
        if run.video.is_some() {
            command.arg("--ffmpeg").arg(stand_in_encoder());
        }
        let played = output_or_skip_without_adapter(command)?;
        assert!(!played.status.success(), "the run succeeded");
        assert!(played.stdout.is_empty(), "a failed run prints a document");
        Some(Failure {
            stderr: String::from_utf8_lossy(&played.stderr).into_owned(),
            written: outputs.iter().map(|output| output.exists()).collect(),
            outputs,
        })
    }

    /// The level as it was installed, drawn by static capture from `frame`'s
    /// camera with the promotion of each tagged light held at `weight`. Fails
    /// where one of them holds no shadow slot in that view.
    pub(crate) fn pinned(&self, frame: Frame, tags: &[&str], weight: f32) -> Option<Shot> {
        let pins: Vec<Value> = tags
            .iter()
            .map(|tag| json!({ "tag": tag, "weight": weight }))
            .collect();
        self.installed(frame, "force_promotion", json!(pins), &[])
    }

    /// The level as it was installed, drawn by static capture from `frame`'s
    /// camera at `reflection_quality` with all of it loaded, whatever the
    /// camera sees. Needs [`Self::bake_loadable_whole`].
    pub(crate) fn all_resident(&self, frame: Frame, reflection_quality: &str) -> Option<Shot> {
        let modes = [
            ("POSTRETRO_SH_STREAMING", "off"),
            ("POSTRETRO_LIGHTMAP_STREAMING", "all-resident"),
            ("POSTRETRO_REFLECTION_PROBE_STREAMING", "all-resident"),
        ];
        let quality = json!(reflection_quality);
        self.installed(frame, "reflection_quality", quality, &modes)
    }

    /// A static capture from `frame`'s camera whose scene gives `key` as
    /// `value`.
    fn installed(
        &self,
        frame: Frame,
        key: &str,
        value: Value,
        env: &[(&str, &str)],
    ) -> Option<Shot> {
        let folder = tempfile::tempdir().expect("create the capture's folder");
        let output = folder.path().join("installed.png");
        let mut scene = frame.json(&output);
        let fields = scene.as_object_mut().expect("a frame is an object");
        fields.remove("tick");
        fields.insert("map".into(), json!(self.map));
        fields.insert(key.into(), value);
        let path = folder.path().join("scene.json");
        fs::write(&path, scene.to_string()).expect("write the capture scene");
        let mut command = capture_command(&workspace_root(), &path);
        command.envs(env.iter().copied());
        run_or_skip_without_adapter(command)?;
        Some(Shot::read(frame, &output))
    }

    /// Plays `run`, which must record a video, through the machine's ffmpeg.
    /// `None` without an adapter.
    pub(crate) fn record(&self, run: &Run) -> Option<Recorded> {
        let video = run.video.as_ref().expect("the run records a video");
        let folder = tempfile::tempdir().expect("create the run's folder");
        let outputs = run.outputs(folder.path());
        run_or_skip_without_adapter(self.command(run, folder.path(), Some(&outputs)))?;
        Some(Recorded::new(folder, video, &outputs))
    }

    /// As [`Self::record`], writing to a folder that the runspec names `subfolder`
    /// and no more. The engine starts in the folder above it.
    pub(crate) fn record_in(&self, subfolder: &str, run: &Run) -> Option<Recorded> {
        let video = run.video.as_ref().expect("the run records a video");
        let folder = tempfile::tempdir().expect("create the run's folder");
        let outputs = run.outputs(&folder.path().join(subfolder));
        let mut command = self.command(run, folder.path(), Some(&outputs));
        let relative = run.json(&self.map, Some(&run.outputs(Path::new(subfolder))));
        fs::write(folder.path().join("run.json"), relative.to_string()).expect("write the runspec");
        command.current_dir(folder.path());
        run_or_skip_without_adapter(command)?;
        Some(Recorded::new(folder, video, &outputs))
    }

    /// Plays `run`, which must ask for a contact sheet alone. `None` without an
    /// adapter.
    pub(crate) fn sheet(&self, run: &Run) -> Option<Sheet> {
        let video = run.video.as_ref().expect("the run records a video");
        let folder = tempfile::tempdir().expect("create the run's folder");
        let outputs = run.outputs(folder.path());
        run_or_skip_without_adapter(self.command(run, folder.path(), Some(&outputs)))?;
        video.sheet_at(&outputs)
    }

    /// Plays `run`, which must record a video, and collects the frames it hands
    /// its encoder, a stand-in for ffmpeg. `None` without an adapter.
    pub(crate) fn take(&self, run: &Run) -> Option<Take> {
        let video = run.video.as_ref().expect("the run records a video");
        let folder = tempfile::tempdir().expect("create the run's folder");
        let outputs = run.outputs(folder.path());
        let mut command = self.command(run, folder.path(), Some(&outputs));
        command.arg("--ffmpeg").arg(stand_in_encoder());
        let played = run_or_skip_without_adapter(command)?;
        assert!(outputs[0].exists(), "the video has its own name");
        Some(Take {
            dump: played.stdout,
            stderr: String::from_utf8_lossy(&played.stderr).into_owned(),
            shots: video.pictures(&sent_frames(folder.path())),
            sheet: video.sheet_at(&outputs),
        })
    }

    /// The runspec names no output where `outputs` is `None`.
    fn command(&self, run: &Run, folder: &Path, outputs: Option<&[PathBuf]>) -> Command {
        let spec = run.json(&self.map, outputs);
        for output in outputs.unwrap_or_default() {
            let folder = output.parent().expect("an output is in a folder");
            fs::create_dir_all(folder).expect("create an output's folder");
        }
        let runspec = folder.join("run.json");
        fs::write(&runspec, spec.to_string()).expect("write the runspec");
        let mut command = Command::new(env!("CARGO_BIN_EXE_postretro-engine"));
        command
            .arg("--headless")
            .arg(&runspec)
            .envs(run.env.iter().copied())
            .current_dir(workspace_root());
        // What this machine sets of them is not the test's.
        for variable in STREAMING_VARIABLES {
            if !run.env.iter().any(|(name, _)| *name == variable) {
                command.env_remove(variable);
            }
        }
        if let Some(config_home) = &run.config_home {
            command.env("XDG_CONFIG_HOME", config_home);
        }
        command
    }
}

pub(crate) fn stand_in_encoder() -> PathBuf {
    postretro_test_built_binary::built_binary("stand-in-encoder")
}

fn sent_frames(folder: &Path) -> Vec<u8> {
    fs::read(sent_file(folder)).expect("read the frames")
}

/// The frames the stand-in kept in `folder`, beside the name the engine gave it:
/// a temporary one.
pub(crate) fn sent_file(folder: &Path) -> PathBuf {
    let kept: Vec<PathBuf> = fs::read_dir(folder)
        .expect("read the run's folder")
        .map(|entry| entry.expect("read an entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "raw"))
        .collect();
    let [kept] = &kept[..] else {
        panic!("one encoder ran: {kept:?}");
    };
    kept.clone()
}

/// What a test may replace of the mod.
#[derive(Clone, Copy)]
pub(crate) struct Variant<'a> {
    /// The Luau source of the mod's `render` table.
    pub(crate) render: &'a str,
    /// Whether the player spawns holding a weapon.
    pub(crate) player_armed: bool,
    /// Whether the weapon the player sees authors look lag, kicks and idle
    /// drift beside its reload dip.
    pub(crate) weapon_feel: bool,
    /// Whether the player holds, in arms, a weapon with a reload clip.
    pub(crate) weapon_clips: bool,
}

impl Default for Variant<'_> {
    fn default() -> Self {
        Self {
            render: "nil",
            player_armed: true,
            weapon_feel: false,
            weapon_clips: false,
        }
    }
}

/// A run that failed.
pub(crate) struct Failure {
    pub(crate) stderr: String,
    pub(crate) outputs: Vec<PathBuf>,
    /// Which of `outputs` exist.
    pub(crate) written: Vec<bool>,
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create a fixture folder");
    let entries = fs::read_dir(from).unwrap_or_else(|err| panic!("read {}: {err}", from.display()));
    for entry in entries {
        let path = entry.expect("read a fixture entry").path();
        let target = to.join(path.file_name().expect("an entry has a name"));
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            fs::copy(&path, &target).expect("copy a fixture file");
        }
    }
}

pub(crate) struct Captured {
    /// Stdout, byte for byte.
    pub(crate) dump: Vec<u8>,
    pub(crate) document: Value,
    pub(crate) stderr: String,
    /// In tick order; captures of one tick in the order they were added.
    pub(crate) shots: Vec<Shot>,
}

impl Captured {
    pub(crate) fn at(&self, tick: u32, view: impl Into<View>) -> &Shot {
        let view = view.into();
        self.shots
            .iter()
            .find(|shot| shot.frame.tick == tick && shot.frame.view == view)
            .unwrap_or_else(|| panic!("no capture at tick {tick} from {view:?}"))
    }

    /// The capture of room `index`.
    pub(crate) fn room(&self, tick: u32, index: u32) -> &Shot {
        self.at(tick, Camera::of_room(index))
    }
}

/// Fails unless both runs drew every capture of `first` alike.
// `assert_eq` would print both files.
pub(crate) fn assert_same_pngs(first: &Captured, second: &Captured, why: &str) {
    for shot in &first.shots {
        let other = second.at(shot.frame.tick, shot.frame.view);
        assert!(
            shot.png == other.png,
            "{why}: tick {} from {:?} has other bytes",
            shot.frame.tick,
            shot.frame.view
        );
    }
}
