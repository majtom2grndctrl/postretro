//! A level's strikes run on its own models' clips: from its install, through a
//! hot reload, and no longer than it stays loaded.
//! See: context/lib/entity_model.md §Components (Weapon activations)

use super::lifecycle_environment_install_tests::commit_staged_manifest;
use super::lifecycle_test_fixtures::*;
use super::*;

use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{EntityId, Transform};

/// The dev blade's own model, its first strike playing `clip`.
fn manifest(clip: &str) -> String {
    format!(
        "globalThis.__postretroModManifest = {{ name: 'Blades', id: 'blades', version: '1', \
         entities: [{{ canonicalName: 'sword', components: {{ weapon: {{ \
         damage: 5, range: 2, resolution: 'melee', viewmodel: 'models/blade/view.gltf', \
         primary: {{ trigger: 'press', recoveryMs: 700, steps: [{{ \
         kind: 'strike', name: 'cut', arc: 90, view: {{ clip: '{clip}' }} }}] }} }} }} }}] }};"
    )
}

/// The first strike's length, window and source, in the table and on `weapon`.
fn sword(app: &App, weapon: Option<EntityId>) -> (u32, (u32, u32), &'static str) {
    let ctx = script_ctx(app);
    let registry = ctx.registry.borrow();
    let rows = registry.strike_timings().rows();
    let row = rows.iter().find(|row| &*row.owner == "sword").unwrap();
    if let Some(weapon) = weapon {
        let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
        let program = weapon.activation_programs.primary.as_ref().unwrap();
        assert_eq!(program.strikes[0].timing, row.timing, "it runs on its row");
    }
    (
        row.timing.swing_ms,
        row.timing.window_ms,
        row.source.as_str(),
    )
}

#[test]
fn a_levels_clips_time_its_strikes_from_install_through_a_reload_until_it_unloads() {
    let root = tempfile::tempdir().unwrap();
    let write = |clip| std::fs::write(root.path().join("start-script.js"), manifest(clip)).unwrap();
    let mut app = test_app();
    // A reload keeps the view model it finds, so the mod begins with one.
    let mut booted = descriptor("sword");
    let weapon = serde_json::from_value(serde_json::json!({
        "damage": 5, "range": 2, "resolution": "melee", "viewmodel": "models/blade/view.gltf",
        "primary": { "trigger": "press", "recoveryMs": 700,
            "steps": [{ "kind": "strike", "name": "cut", "arc": 90 }] },
    }));
    booted.weapon = Some(weapon.unwrap());
    let ctx = script_ctx(&app);
    ctx.data_registry
        .borrow_mut()
        .replace_entity_types(vec![booted]);
    write("slash");
    commit_staged_manifest(&mut app, root.path());
    assert_eq!(
        sword(&app, None),
        (0, (0, 0), "ms_clip_missing"),
        "no level"
    );

    let world = level_world("blades", 1);
    install_capture_world(&mut app, &world);
    app.level = Some(world);
    let slash = (400, (120, 200), "clip");
    assert_eq!(sword(&app, None), slash, "installed");

    let kinds = ctx.data_registry.borrow().entities.clone();
    let kind = kinds
        .iter()
        .find(|kind| kind.canonical_name.as_deref() == Some("sword"));
    let descriptor = kind.unwrap().weapon.as_ref().unwrap();
    let held = WeaponComponent::from_descriptor_with_canonical(descriptor, Some("sword"));
    let weapon = {
        let mut registry = ctx.registry.borrow_mut();
        let weapon = registry.spawn(Transform::default());
        registry.set_component(weapon, held).unwrap();
        weapon
    };
    assert_eq!(sword(&app, Some(weapon)), slash);

    write("overhead");
    commit_staged_manifest(&mut app, root.path());
    let overhead = (600, (250, 330), "clip");
    assert_eq!(sword(&app, Some(weapon)), overhead, "reloaded");

    app.unload_level();
    assert_eq!(
        sword(&app, None),
        (0, (0, 0), "ms_clip_missing"),
        "unloaded"
    );
}
