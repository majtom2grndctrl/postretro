//! What a level reports of its textures: at its commit, after a reload that
//! changes a surface or an impact default, and at no other reload.
//! See: context/lib/resource_management.md §3

use std::path::{Path, PathBuf};

use postretro_level_format::surface_class::{SurfaceClassSection, TextureSurface};
use postretro_telemetry::{Envelope, Hub, Kind};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::lifecycle_environment_install_tests::commit_staged_manifest;
use super::lifecycle_test_fixtures::{level_world, method_source, telemetry_hub, test_app};
use crate::App;

const CONCRETE: u16 = 0;
const TILE: u16 = 2;

/// A level wearing concrete, sky and a tile no engine surface claims.
fn tiled_level() -> postretro_level_loader::LevelWorld {
    let mut level = level_world("tiled", 1);
    level.texture_names = ["walls/concrete_03", "sky/night", "walls/tile_01"]
        .map(str::to_owned)
        .to_vec();
    level.surface_classes = SurfaceClassSection {
        textures: vec![
            TextureSurface::Opaque,
            TextureSurface::Sky,
            TextureSurface::Opaque,
        ],
    };
    level
}

fn write_mod(root: &Path, fields: &str) {
    std::fs::write(
        root.join("start-script.js"),
        format!(
            "globalThis.__postretroModManifest = \
             {{ name: 'Tiles', id: 'tiles', version: '1', {fields} }};"
        ),
    )
    .expect("the start script is written");
}

fn reports(hub: &Hub) -> Vec<Envelope> {
    hub.lines()
        .iter()
        .map(|line| Envelope::parse_line(line).expect("an envelope"))
        .filter(|event| event.kind == Kind::TextureSurfaces)
        .collect()
}

/// The log's report blocks so far.
fn blocks(capture: &LogCapture) -> Vec<String> {
    capture
        .records()
        .into_iter()
        .map(|record| record.message)
        .filter(|message| message.starts_with("[Surfaces]"))
        .collect()
}

/// The surface name a hit on `texture` finds.
fn surface_of(app: &App, texture: u16) -> Option<String> {
    let session = app.session.as_ref().unwrap();
    let data = session.scripting.script_ctx.data_registry.borrow();
    let id = app.presentation.surfaces.by_texture().of_texture(texture)?;
    data.surfaces.get(id).map(|surface| surface.name.clone())
}

fn claimed(texture: &str, surface: &str, throws: Value) -> Value {
    json!({ "texture": texture, "surface": surface, "throws": throws })
}

#[test]
fn a_level_reports_its_textures_and_reports_again_when_a_reload_changes_them() {
    let capture = LogCapture::start();
    let (hub, _scope) = telemetry_hub();
    let mut app = test_app();
    app.install_level_payload(tiled_level(), PathBuf::from("baked"))
        .expect("the level installs");
    app.report_level_surfaces();

    let concrete = claimed(
        "walls/concrete_03",
        "@postretro.concrete",
        json!("@postretro.chips"),
    );
    let [installed] = reports(&hub).try_into().expect("one report");
    assert_eq!(
        installed.payload,
        json!({
            "claimed": [concrete.clone()],
            "unclaimed": ["walls/tile_01"],
            "unclaimed_throws": "@postretro.dust",
        })
    );
    assert_eq!(
        blocks(&capture),
        [
            "[Surfaces] textures a surface claims: 1, textures none claims: 1\n  \
          walls/concrete_03: `@postretro.concrete`, throws `@postretro.chips`\n  \
          walls/tile_01: no surface, throws `@postretro.dust`"
        ]
    );
    assert_eq!(surface_of(&app, TILE), None);

    // Adding the entry moves the texture from the second list to the first.
    let tile = "surfaces: [{ kind: 'surface', name: 'tile', textures: ['tile'], \
                impact: { particles: false } }]";
    let mod_root = tempfile::tempdir().expect("temporary mod root");
    write_mod(mod_root.path(), tile);
    commit_staged_manifest(&mut app, mod_root.path());
    let silent_tile = claimed("walls/tile_01", "tile", Value::Null);
    let after = reports(&hub);
    assert_eq!(after.len(), 2);
    assert_eq!(
        after[1].payload,
        json!({
            "claimed": [concrete.clone(), silent_tile.clone()],
            "unclaimed": [],
            "unclaimed_throws": "@postretro.dust",
        })
    );
    assert_eq!(blocks(&capture).len(), 2);
    // Hits follow it, though every engine surface's place moved.
    assert_eq!(surface_of(&app, TILE).as_deref(), Some("tile"));
    assert_eq!(
        surface_of(&app, CONCRETE).as_deref(),
        Some("@postretro.concrete")
    );

    // A reload that leaves both alone says nothing; a new default does.
    commit_staged_manifest(&mut app, mod_root.path());
    assert_eq!(reports(&hub).len(), 2);
    write_mod(
        mod_root.path(),
        &format!(
            "{tile}, impact: {{ surface: \
             {{ particles: {{ kind: 'particles', name: '@postretro.sparks' }} }} }}"
        ),
    );
    commit_staged_manifest(&mut app, mod_root.path());
    let after = reports(&hub);
    assert_eq!(after.len(), 3);
    assert_eq!(
        after[2].payload["unclaimed_throws"],
        json!("@postretro.sparks")
    );
    assert_eq!(blocks(&capture).len(), 3);

    app.unload_level();
    assert_eq!(surface_of(&app, CONCRETE), None);
}

/// An event names the level the envelope holds, so the report waits for it.
#[test]
fn a_commit_reports_under_its_own_level() {
    let commit = method_source(include_str!("lifecycle_commit.rs"), "commit_held_bundle").unwrap();
    let named = commit.find("set_level(level)").unwrap();
    assert!(named < commit.find("self.report_level_surfaces()").unwrap());
}
