// The preview against a mod on disk: a save reaches the section, a broken one is refused with its
// reason, and the level's anchors, textures and controls stand.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, the preview row)

use std::fs;
use std::path::{Path, PathBuf};

use postretro_level_format::sky::{SkyControl, SkyHelperRule, SkySection, SkyTexture};
use postretro_level_format::surface_class::TextureSurface;
use postretro_render_cpu::sky::test_fixtures::every_rule;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::level_load::test_support::test_pool;
use crate::sky::SkyControls;
use crate::sky::test_fixtures::{limiter, set};
use crate::startup::lifecycle::tests::{CommitCase, commit_case, frame_hash, gpu_app};

const ANCHOR: [f32; 3] = [4.0, 30.0, -2.0];
const TEXTURE: u32 = 7;

const TOKENS: &str = r#"return { night = { 0.01, 0.02, 0.03 } }"#;

/// Two controls, `power` used before `clouds`, and a layer a script may reorder.
fn module(sky: &str, layers: &str) -> String {
    format!(
        r#"
        local Sky = require("postretro/sky")
        local tokens = require("skies/tokens")
        local power = Sky.defineSkyControl("power")
        local clouds = Sky.defineSkyControl("clouds")
        local haze = Sky.defineSkyControl("haze", {{ start = 0 }})
        local city = Sky.horizonLayer({{ image = "skies/city", glow = Sky.drivenBy(power) }})
        local deck = Sky.overheadLayer({{ image = "skies/deck", height = 500, texel = 8,
          visible = Sky.drivenBy(clouds) }})
        local mist = Sky.horizonLayer({{ image = "skies/city", visible = Sky.drivenBy(haze) }})
        return {{ Sky.defineSky("{sky}", {{
          zenith = tokens.night, horizon = {{ 0.1, 0.04, 0.02 }}, wind = 90,
          moon = {{ angles = {{ -40, 200, 0 }}, color = {{ 0.1, 0.16, 0.17 }} }},
          cityGlow = {{ color = {{ 0.6, 0.2, 0.07 }}, strength = 1 }},
          layers = {layers},
        }}) }}
        "#
    )
}

struct Mod(tempfile::TempDir);

impl Mod {
    fn new() -> Self {
        let held = Self(tempfile::tempdir().expect("a temporary mod"));
        held.write("skies.luau", &module("rooftop", "{ city, deck }"));
        held.write("skies/tokens.luau", TOKENS);
        held.image("skies/city", [20, 20, 30, 255]);
        held.image("skies/deck", [90, 90, 90, 128]);
        held
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.root().join(name);
        fs::create_dir_all(path.parent().expect("a file has a parent")).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn image(&self, name: &str, colour: [u8; 4]) {
        let path = self.root().join(format!("textures/{name}.png"));
        fs::create_dir_all(path.parent().expect("a file has a parent")).unwrap();
        image::RgbaImage::from_pixel(8, 8, image::Rgba(colour))
            .save(path)
            .unwrap();
    }

    /// A reader for a level built from the mod as it stands, its sky then placed
    /// as a compiler places it.
    fn level(&self) -> (Reader, SkySection) {
        let mut reader = Reader::new(
            self.root().to_path_buf(),
            PreviewLevel::holding(nameplate("rooftop")),
        );
        let mut baked = reader.read().section.expect("the mod builds");
        baked.skies[0].anchor = ANCHOR;
        baked.textures = vec![SkyTexture {
            texture: TEXTURE,
            sky: 0,
        }];
        let mut reader = Reader::new(
            self.root().to_path_buf(),
            PreviewLevel::holding(baked.clone()),
        );
        let first = reader.read();
        assert!(first.section.is_some(), "{:?}", first.warnings);
        (reader, baked)
    }
}

/// A level holding a sky of this name and nothing yet known of it.
fn nameplate(name: &str) -> SkySection {
    let mut section = SkySection::default();
    section.skies.push(postretro_level_format::sky::SkyRecord {
        name: name.to_owned(),
        anchor: [0.0; 3],
        zenith: [0.0; 3],
        horizon: [0.0; 3],
        wind: 0.0,
        moon_angles: [0.0; 3],
        moon_colour: [0.0; 3],
        city_glow: [0.0; 3],
        city_glow_strength: postretro_level_format::sky::DrivenNumber {
            control: None,
            from: 0.0,
            to: 0.0,
        },
        layers: Vec::new(),
    });
    section
}

fn names(controls: &[SkyControl]) -> Vec<&str> {
    controls.iter().map(|control| &*control.name).collect()
}

fn said(read: &SkyRead, words: &[&str]) -> bool {
    read.warnings
        .iter()
        .any(|warning| words.iter().all(|word| warning.contains(word)))
}

#[test]
fn saving_a_token_changes_the_sky_and_keeps_what_the_level_knows_of_it() {
    let held = Mod::new();
    let (mut reader, baked) = held.level();
    held.write("skies/tokens.luau", "return { night = { 0.5, 0.0, 0.0 } }");

    let read = reader.read();
    let section = read.section.expect("a sound save is taken");

    assert_eq!(section.skies[0].zenith, [0.5, 0.0, 0.0]);
    assert_eq!(section.skies[0].anchor, ANCHOR);
    assert_eq!(section.textures, baked.textures);
    assert_eq!(section.controls, baked.controls);
    assert!(read.warnings.is_empty(), "{:?}", read.warnings);
}

#[test]
fn saving_an_image_changes_the_sky_and_the_image_is_watched() {
    let held = Mod::new();
    let (mut reader, _) = held.level();
    let watched = reader.watched();
    for name in ["textures/skies/city.png", "textures/skies/city_n.png"] {
        assert!(watched.contains(&held.root().join(name)), "{name}");
    }
    assert!(
        watched.iter().any(|path| path.ends_with("tokens.luau")),
        "{watched:?}"
    );
    let before = reader.read().section.expect("reads");
    held.image("skies/city", [255, 0, 0, 255]);

    let after = reader.read().section.expect("a sound save is taken");

    assert_ne!(before.images, after.images);
}

#[test]
fn a_reordered_sky_keeps_the_levels_controls_where_they_stand() {
    let held = Mod::new();
    let (mut reader, baked) = held.level();
    assert_eq!(names(&baked.controls), ["power", "clouds"]);
    // `clouds` is now used first, and `haze` is new.
    held.write("skies.luau", &module("rooftop", "{ deck, mist, city }"));

    let section = reader.read().section.expect("a sound save is taken");

    assert_eq!(names(&section.controls), ["power", "clouds", "haze"]);
    let drives = |layer: usize| {
        let layer = &section.skies[0].layers[layer];
        let helper = layer.glow.iter().chain(&layer.visible).next().unwrap();
        match helper.rule {
            SkyHelperRule::DrivenBy { control, .. } => control,
            _ => panic!("a drivenBy"),
        }
    };
    assert_eq!([drives(0), drives(1), drives(2)], [1, 2, 0]);
}

#[test]
fn a_previewed_sky_leaves_every_controls_value_and_record_alone() {
    let held = Mod::new();
    let (mut reader, baked) = held.level();
    let mut controls = SkyControls::for_level(&baked);
    controls.queue(set("power", 0.25, 0.0));
    controls.apply_pending(1.0);
    let before = controls.present(2.0, &limiter(false)).cloned();
    controls.finish_presentation(true);
    let record = controls.record().to_vec();
    held.write("skies.luau", &module("rooftop", "{ deck, mist, city }"));

    controls.follow_sky(&reader.read().section.expect("a sound save is taken"));

    assert_eq!(controls.record(), record);
    assert_eq!(controls.present(2.0, &limiter(false)), before.as_ref());
}

#[test]
fn a_broken_script_names_its_file_and_fault_and_the_sky_stays() {
    let held = Mod::new();
    let (mut reader, _) = held.level();
    held.write("skies/tokens.luau", "return { night = ");

    let read = reader.read();

    assert!(read.section.is_none());
    assert!(
        said(&read, &["skies.luau", "tokens", "the running sky stays"]),
        "{:?}",
        read.warnings
    );
    // Fixing it is seen, and taken.
    held.write("skies/tokens.luau", TOKENS);
    assert!(reader.read().section.is_some());
}

#[test]
fn a_cut_short_image_names_its_file_and_the_sky_stays() {
    let held = Mod::new();
    let (mut reader, _) = held.level();
    let path = held.root().join("textures/skies/city.png");
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..bytes.len() / 2]).unwrap();

    let read = reader.read();

    assert!(read.section.is_none());
    assert!(
        said(&read, &["textures/skies/city.png"]),
        "{:?}",
        read.warnings
    );
    assert!(
        said(&read, &["the running sky stays"]),
        "{:?}",
        read.warnings
    );
}

#[test]
fn a_bad_value_names_its_layer_and_field_and_the_sky_stays() {
    let held = Mod::new();
    let (mut reader, _) = held.level();
    let broken = module("rooftop", "{ city, deck }").replace("height = 500", "height = -1");
    held.write("skies.luau", &broken);

    let read = reader.read();

    assert!(read.section.is_none());
    assert!(
        said(&read, &["skies.luau", "rooftop", "height"]),
        "{:?}",
        read.warnings
    );
}

#[test]
fn a_sky_the_level_loses_warns_that_the_baked_light_is_stale() {
    let held = Mod::new();
    let (mut reader, _) = held.level();
    held.write("skies.luau", &module("penthouse", "{ city, deck }"));

    let read = reader.read();

    assert!(read.section.is_none());
    assert!(
        said(&read, &["'rooftop'", "baked sunlight", "prl-build"]),
        "{:?}",
        read.warnings
    );
    assert!(
        said(&read, &["'penthouse'", "gains its sky", "prl-build"]),
        "{:?}",
        read.warnings
    );
}

#[test]
fn a_save_that_leaves_the_sky_textures_alone_says_nothing_of_the_light() {
    let held = Mod::new();
    let (mut reader, _) = held.level();
    held.write("skies.luau", &module("rooftop", "{ deck, city }"));

    let read = reader.read();

    assert!(read.section.is_some());
    assert!(!said(&read, &["baked"]), "{:?}", read.warnings);
}

#[test]
fn a_level_with_no_sky_hears_of_a_sky_that_can_bake_now() {
    let held = Mod::new();
    held.write("skies.luau", "return {}");
    let mut reader = Reader::new(held.root().to_path_buf(), PreviewLevel::default());
    assert!(reader.read().warnings.is_empty());
    held.write("skies.luau", &module("rooftop", "{ city, deck }"));

    let read = reader.read();

    assert!(read.section.is_none());
    assert!(
        said(&read, &["'rooftop'", "rebuild"]),
        "{:?}",
        read.warnings
    );
}

#[test]
fn the_watch_hands_over_a_save_and_stops_with_its_preview() {
    let held = Mod::new();
    let (_, baked) = held.level();
    let preview = SkyPreview::start(held.root(), PreviewLevel::holding(baked), SystemTime::now())
        .expect("a level with a sky is watched");
    let wait = |patience: Duration| preview.reads.recv_timeout(patience);

    // Nothing was saved, so the load hands nothing over.
    assert!(wait(4 * POLL).is_err());
    held.write("skies/tokens.luau", "return { night = { 0.25, 0.0, 0.0 } }");

    let read = wait(Duration::from_secs(20)).expect("the save is read");
    let section = read.section.expect("a sound save is taken");
    assert_eq!(section.skies[0].zenith, [0.25, 0.0, 0.0]);
}

// A read cannot tell which side of a save it fell on, so a file it had never
// looked at counts as unread if it was saved since the read began.
#[test]
fn a_file_saved_during_the_read_that_found_it_is_read_again() {
    let began = SystemTime::now();
    let earlier = Some((began - Duration::from_secs(9), 10));
    let during = Some((began + Duration::from_millis(5), 12));
    let seen = |files: &[(&str, Option<(SystemTime, u64)>)]| -> Seen {
        let files = files.iter();
        files
            .map(|&(name, state)| (PathBuf::from(name), state))
            .collect()
    };
    let before = seen(&[("skies.ts", earlier), ("skies/tokens.ts", earlier)]);
    let now = seen(&[
        ("skies.ts", earlier),
        ("skies/tokens.ts", during),
        ("skies/layers.ts", during),
        ("skies/controls.ts", earlier),
    ]);

    let next = after_read(&before, began, now.clone());

    // Compared with the same files again, only the two saved ones differ.
    let differ = now.iter().filter(|(path, state)| next[*path] != **state);
    let differ: Vec<_> = differ.map(|(path, _)| path.clone()).collect();
    assert_eq!(
        differ,
        ["skies/layers.ts", "skies/tokens.ts"].map(PathBuf::from)
    );
    // The read that follows has looked at every file, so the watch rests.
    let again = SystemTime::now();
    assert_eq!(after_read(&now, again, now.clone()), now);
}

// The whole way through the engine: a committed level's drawn sky changes on a
// save, and script's hold on its controls does not.
#[test]
fn a_save_reaches_the_frame_of_a_running_level() {
    let test = "a_save_reaches_the_frame_of_a_running_level";
    let mut case = CommitCase::textured();
    case.edit_world = Some(|world| {
        let mut sky = every_rule(0.0).level();
        sky.textures = vec![SkyTexture { texture: 0, sky: 0 }];
        world.surface_classes.textures = vec![TextureSurface::Sky];
        world.sky = Some(sky);
    });
    let Some(mut app) = gpu_app(test, &case.content_root) else {
        return;
    };
    commit_case(&mut app, &test_pool(), &case);
    app.queue_sky_control(set("power", 0.25, 0.0));
    app.apply_pending_sky_controls();
    let record = app.presentation.sky_controls.record().to_vec();
    assert_eq!(record.len(), 1);
    let level = app.level.as_ref().map(PreviewLevel::of);
    let level = level.expect("the level is committed");
    assert!(level.shows_a_sky());
    let running = frame_hash(&mut app);
    assert_eq!(
        frame_hash(&mut app),
        running,
        "nothing else moves the frame"
    );

    let held = Mod::new();
    let since = SystemTime::now();
    app.sky_preview = SkyPreview::start(held.root(), level, since);
    let saved = held.write("skies.luau", &module("night", "{ city, deck }"));
    // A file's time can come from a coarser clock, which lags `since`.
    let saved = fs::File::options().write(true).open(saved).unwrap();
    saved.set_modified(since + Duration::from_secs(1)).unwrap();
    let log = LogCapture::start();
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while frame_hash(&mut app) == running {
        assert!(std::time::Instant::now() < deadline, "{:?}", log.records());
        std::thread::sleep(POLL / 4);
        app.poll_sky_preview();
    }

    log.assert_logged(log::Level::Info, "[SkyPreview] the running sky is updated");
    assert_eq!(app.presentation.sky_controls.record(), record);
}

#[test]
fn a_mod_with_no_sky_starts_no_preview() {
    let empty = tempfile::tempdir().unwrap();
    let preview = SkyPreview::start(empty.path(), PreviewLevel::default(), SystemTime::now());
    assert!(preview.is_none());
}
