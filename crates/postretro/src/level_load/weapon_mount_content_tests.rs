//! The dev player's `mesh.mounts` against the committed bakes, read
//! from the table rather than a directory: each listed model is a declared
//! (VERIFIED) fit on exo_red's `hand_r`, sits beside its weapon's viewmodel as
//! `exo_red.gltf` with its own `exo_red.bin`, and is never a viewmodel. The
//! table covers the dev arsenal, so the dev player's install warns about no
//! missing entry.
//! See: context/lib/resource_management.md §7 · docs/weapon-mounts.md

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use postretro_entities::data_descriptors::MountDescriptor;
use postretro_model::gltf_loader::{LoadedModel, load_model};
use postretro_model::mount::{
    MountThresholds, REFERENCE_MOUNT_CLIP, REFERENCE_MOUNT_TIME, check_declared_weapon_mount,
};
use postretro_scripting_core::data_descriptors::EntityTypeDescriptor;

use super::model_tests::{dev_content_root, dev_descriptors, real_sweep, record};

/// The rig every dev player bake is fitted to.
const HOLDER_MODEL: &str = "models/exo_red/model.gltf";
/// The socket the table mounts on, and the one `--mount-joint hand_r` checks.
const MOUNT_SOCKET: &str = "hand_r";
/// A bake is named for its rig, beside the weapon's viewmodel.
const BAKE_FILE: &str = "exo_red.gltf";
const BAKE_BUFFER: &str = "exo_red.bin";

/// The weapons exo_red's table must cover, by canonical name.
const EXO_RED_TABLE_WEAPONS: [&str; 15] = [
    "reference_shotgun",
    "reference_pistol",
    "reference_rifle",
    "reference_plasma_bolt",
    "reference_rocket",
    "incendiary_rifle",
    "selector_rifle",
    "dev_blade",
    "dev_hammer",
    "dev_fists",
    "wieldable_fixture_auto",
    "wieldable_fixture_press",
    "coop_health_weapon",
    "coop_heat_test",
    "mend_pistol",
];

fn player(descriptors: &[EntityTypeDescriptor]) -> &EntityTypeDescriptor {
    descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some("player"))
        .expect("the dev mod registers the player")
}

fn player_table(descriptors: &[EntityTypeDescriptor]) -> &[MountDescriptor] {
    player(descriptors)
        .mesh
        .as_ref()
        .expect("the dev player has a mesh")
        .mounts
        .as_deref()
        .expect("the dev player declares mesh.mounts")
}

fn weapon_viewmodel<'a>(descriptors: &'a [EntityTypeDescriptor], weapon: &str) -> Option<&'a str> {
    descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(weapon))?
        .weapon
        .as_ref()?
        .viewmodel
        .as_deref()
}

/// A content-relative path's folder and file name, split on `/` (content
/// paths always use forward slashes, whatever the host).
fn split_content_path(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}

fn content_path(root: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part))
}

/// The `buffers[].uri` values of a glTF document.
fn buffer_uris(gltf: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(gltf).map_err(|error| format!("read: {error}"))?;
    let document: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("parse JSON: {error}"))?;
    Ok(document["buffers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|buffer| buffer["uri"].as_str().unwrap_or_default().to_string())
        .collect())
}

/// Every way `table` breaks the Content contract, one line per violation:
/// each model listed for `socket` resolves under `content_root`, loads,
/// declares `extras.mount` with its applied euler, passes the declared check
/// on `holder` (named `holder_name` in each line) at the reference pose, sits
/// beside its entry weapon's viewmodel as [`BAKE_FILE`] over [`BAKE_BUFFER`],
/// and is no weapon's viewmodel.
fn table_violations(
    table: &[MountDescriptor],
    descriptors: &[EntityTypeDescriptor],
    holder_name: &str,
    holder: &LoadedModel,
    content_root: &Path,
) -> Vec<String> {
    let viewmodels: BTreeSet<&str> = descriptors
        .iter()
        .filter_map(|descriptor| descriptor.weapon.as_ref()?.viewmodel.as_deref())
        .collect();
    let mut violations = Vec::new();
    for entry in table {
        let weapon = entry.item.as_str();
        // `attachments` only, on purpose: this is a pawn's table, and a pawn
        // ignores `holstered`.
        let mut sockets: Vec<_> = entry.attachments.iter().flatten().collect();
        sockets.sort();
        for (socket, model) in sockets {
            let mut fail =
                |what: String| violations.push(format!("{weapon} {socket} {model}: {what}"));
            if socket != MOUNT_SOCKET {
                fail(format!(
                    "mounts on {socket:?}; {holder_name}'s bakes are fitted to {MOUNT_SOCKET:?}"
                ));
                continue;
            }
            if viewmodels.contains(model.as_str()) {
                fail("is a weapon viewmodel, not a rig bake".to_string());
            }
            let (folder, file) = split_content_path(model);
            if file != BAKE_FILE {
                fail(format!("is named {file:?}, not {BAKE_FILE:?}"));
            }
            match weapon_viewmodel(descriptors, weapon) {
                Some(viewmodel) if split_content_path(viewmodel).0 == folder => {}
                Some(viewmodel) => {
                    fail(format!("is not in the folder of its viewmodel {viewmodel}"))
                }
                None => fail("its weapon names no registered weapon with a viewmodel".to_string()),
            }
            let path = content_path(content_root, model);
            match buffer_uris(&path) {
                Ok(uris) if uris == [BAKE_BUFFER] => {}
                Ok(uris) => fail(format!(
                    "references buffers {uris:?}, not its own {BAKE_BUFFER}"
                )),
                Err(error) => fail(format!("glTF JSON: {error}")),
            }
            let loaded = match load_model(&path) {
                Ok(loaded) => loaded,
                Err(error) => {
                    fail(format!("does not load: {error}"));
                    continue;
                }
            };
            if !loaded.mount.is_some_and(|mount| mount.euler.is_some()) {
                fail(
                    "declares no extras.mount with its applied euler, so its check would be the UNVERIFIED geometric assist"
                        .to_string(),
                );
                continue;
            }
            match check_declared_weapon_mount(
                holder,
                &loaded,
                REFERENCE_MOUNT_CLIP,
                MOUNT_SOCKET,
                REFERENCE_MOUNT_TIME,
                MountThresholds::default(),
            ) {
                Ok(check) if check.passed() => {}
                Ok(check) => fail(format!(
                    "declared mount check failed on {holder_name}: {}",
                    check.failures.join(", ")
                )),
                Err(error) => fail(format!("declared mount check errored: {error}")),
            }
        }
    }
    violations
}

fn exo_red(content_root: &Path) -> LoadedModel {
    load_model(&content_path(content_root, HOLDER_MODEL))
        .expect("exo_red loads and binds its clips")
}

// Every model the dev player's table lists is a VERIFIED exo_red fit, beside
// its weapon's viewmodel, named for the rig, and no viewmodel.
#[test]
fn every_dev_player_weapon_mount_is_a_verified_exo_red_bake_beside_its_viewmodel() {
    let descriptors = dev_descriptors();
    let content_root = dev_content_root();
    let table = player_table(&descriptors);
    assert!(!table.is_empty(), "the dev player's table lists bakes");
    let violations = table_violations(
        table,
        &descriptors,
        HOLDER_MODEL,
        &exo_red(&content_root),
        &content_root,
    );
    assert!(
        violations.is_empty(),
        "table violations:\n{}",
        violations.join("\n")
    );
}

// The table covers the dev arsenal, one entry per weapon.
#[test]
fn dev_player_weapon_mount_table_covers_exactly_the_dev_arsenal() {
    let descriptors = dev_descriptors();
    let table = player_table(&descriptors);
    let named: Vec<&str> = table.iter().map(|entry| entry.item.as_str()).collect();
    let covered: BTreeSet<&str> = named.iter().copied().collect();
    assert_eq!(
        named.len(),
        covered.len(),
        "one entry per weapon: {named:?}"
    );
    assert_eq!(covered, BTreeSet::from(EXO_RED_TABLE_WEAPONS));
}

// With the dev player's real table, its level install logs no missing-entry
// warning on either net role.
#[test]
fn dev_player_level_install_warns_about_no_missing_weapon_mount_entry() {
    let descriptors = dev_descriptors();
    let loadout = player(&descriptors)
        .inventory
        .as_ref()
        .map(|inventory| inventory.loadout.clone())
        .unwrap_or_default();
    assert!(
        !loadout.is_empty(),
        "the dev player carries a loadout the install checks"
    );
    for connected_client in [false, true] {
        let logs = postretro_test_log_capture::LogCapture::start();
        let _ = real_sweep(
            vec![record("player_spawn", &[], 0)],
            &descriptors,
            connected_client,
        );
        logs.assert_not_logged(
            log::Level::Warn,
            "[Weapon mounts] entity `player` has no mounts entry",
        );
    }
}

// An entry repointed at its weapon's viewmodel fails the table check, so the
// guard cannot pass on a viewmodel standing in for a bake.
#[test]
fn a_weapon_mount_entry_repointed_at_a_viewmodel_fails_the_table_check() {
    let descriptors = dev_descriptors();
    let content_root = dev_content_root();
    let rifle_viewmodel = weapon_viewmodel(&descriptors, "reference_rifle")
        .expect("the reference rifle has a viewmodel")
        .to_string();
    let table = [MountDescriptor {
        item: "reference_rifle".to_string(),
        attachments: Some([(MOUNT_SOCKET.to_string(), rifle_viewmodel)].into()),
        muzzle_socket: None,
        holstered: None,
    }];
    let violations = table_violations(
        &table,
        &descriptors,
        HOLDER_MODEL,
        &exo_red(&content_root),
        &content_root,
    );
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains("is a weapon viewmodel")),
        "{violations:?}"
    );
    assert!(
        violations
            .iter()
            .any(|violation| violation.contains("UNVERIFIED")),
        "the viewmodel declares no mount: {violations:?}"
    );
}

/// `document` with every `extras.mount` removed, as a re-export that drops
/// the fit would leave it.
fn without_extras_mount(document: &str) -> String {
    let mut json: serde_json::Value = serde_json::from_str(document).expect("bake JSON parses");
    let mut removed = 0;
    for list in ["nodes", "meshes"] {
        for item in json[list].as_array_mut().into_iter().flatten() {
            if let Some(extras) = item
                .get_mut("extras")
                .and_then(|extras| extras.as_object_mut())
                && extras.remove("mount").is_some()
            {
                removed += 1;
            }
        }
    }
    assert!(
        removed > 0,
        "the committed bake carries extras.mount to drop"
    );
    serde_json::to_string_pretty(&json).expect("bake JSON writes")
}

// A re-export of a listed bake that drops `extras.mount` fails the table
// check rather than falling back to the geometric assist.
#[test]
fn a_listed_bake_re_exported_without_extras_mount_fails_the_table_check() {
    let descriptors = dev_descriptors();
    let dev_root = dev_content_root();
    let model = "models/cyberpunk_weapons/rifle/exo_red.gltf";
    let scratch = tempfile::tempdir().expect("scratch content root");
    let folder = content_path(scratch.path(), split_content_path(model).0);
    std::fs::create_dir_all(&folder).expect("scratch weapon folder");
    let source = std::fs::read_to_string(content_path(&dev_root, model)).expect("bake reads");
    std::fs::write(
        content_path(scratch.path(), model),
        without_extras_mount(&source),
    )
    .expect("stripped bake writes");
    let source_folder = content_path(&dev_root, split_content_path(model).0);
    for file in [BAKE_BUFFER, "texture.png"] {
        std::fs::copy(source_folder.join(file), folder.join(file))
            .unwrap_or_else(|error| panic!("{file} copies: {error}"));
    }
    let table = [MountDescriptor {
        item: "reference_rifle".to_string(),
        attachments: Some([(MOUNT_SOCKET.to_string(), model.to_string())].into()),
        muzzle_socket: None,
        holstered: None,
    }];

    let violations = table_violations(
        &table,
        &descriptors,
        HOLDER_MODEL,
        &exo_red(&dev_root),
        scratch.path(),
    );
    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(
        violations[0].contains("declares no extras.mount"),
        "{violations:?}"
    );
}

/// The dev NPCs that carry an AR_4 rifle, each on the bake fitted to its rig.
const AR_4_NPCS: [&str; 3] = ["limitator", "rifle_trooper", "rifle_warrior"];

fn descriptor_named<'a>(
    descriptors: &'a [EntityTypeDescriptor],
    name: &str,
) -> &'a EntityTypeDescriptor {
    descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("the dev mod registers `{name}`"))
}

// The limitator and the rifle squads mount their one modal rifle through
// `mesh.mounts`: one entry for the one weapon every attack fires, composing
// exactly one `hand_r` attachment, the AR_4 bake named for its own rig, and no
// dev descriptor names an AR_4 bake as a base attachment.
#[test]
fn dev_npcs_compose_one_hand_attachment_naming_their_own_rig_ar_4_bake() {
    use postretro_sim::scripting::builtins::npc_mounts::compose_attachments;

    let descriptors = dev_descriptors();
    for name in AR_4_NPCS {
        let descriptor = descriptor_named(&descriptors, name);
        let mesh = descriptor.mesh.as_ref().expect("the NPC has a mesh");
        let rig = mesh
            .model
            .split('/')
            .nth(1)
            .expect("a rig's model sits in its own folder");
        let entries: Vec<&str> = mesh
            .mounts
            .iter()
            .flatten()
            .map(|entry| entry.item.as_str())
            .collect();
        assert_eq!(entries, ["squad_rifle"], "{name}: one entry");
        assert_eq!(
            descriptor.behavior.as_ref().unwrap().attack_weapons(),
            ["squad_rifle"],
            "{name}: every attack fires the modal rifle"
        );
        assert_eq!(
            compose_attachments(descriptor, mesh),
            vec![("hand_r".to_string(), format!("models/ar_4/{rig}.gltf"))],
            "{name} mounts its own rig's AR_4 bake and nothing else"
        );
    }
    for descriptor in &descriptors {
        let Some(mesh) = descriptor.mesh.as_ref() else {
            continue;
        };
        for (socket, model) in &mesh.attachments {
            assert!(
                !model.starts_with("models/ar_4/"),
                "{:?} names an AR_4 bake on base socket {socket}; NPCs mount them through mesh.mounts",
                descriptor.canonical_name
            );
        }
    }
}

// Each AR_4 bake carries the rigid `muzzle` node at its barrel tip that an
// NPC's shot origin reads.
#[test]
fn every_ar_4_bake_loads_with_a_rigid_muzzle_socket() {
    use postretro_model::gltf_loader::SocketBinding;

    let folder = content_path(&dev_content_root(), "models/ar_4");
    let mut checked = 0;
    for entry in std::fs::read_dir(&folder).expect("the AR_4 bake folder exists") {
        let path = entry.expect("readable entry").path();
        if path.extension().is_none_or(|ext| ext != "gltf") {
            continue;
        }
        let model = load_model(&path).unwrap_or_else(|error| panic!("{path:?} loads: {error}"));
        assert!(
            matches!(
                model.sockets.get("muzzle"),
                Some(SocketBinding::RigidRest(_))
            ),
            "{path:?} carries a rigid `muzzle` socket"
        );
        checked += 1;
    }
    assert_eq!(
        checked, 4,
        "limitator, trooper and warrior hand bakes, and the limitator's back bake"
    );
}

// The built-in-weapon fixture: `cannon_brute` mounts nothing for its one modal
// cannon (its one entry names a body socket, not a bake), and the muzzle
// resolver reads that socket on the real, loaded model.
#[test]
fn cannon_brute_mounts_no_attachment_and_resolves_its_muzzle_to_the_body_socket() {
    use crate::scripting_systems::hit_zones::{HitZoneStore, ModelLoadWarningOwner};
    use postretro_sim::scripting::builtins::npc_mounts::{compose_attachments, npc_muzzle_mount};
    use postretro_sim::scripting_systems::muzzle_pose::MuzzleMount;

    let descriptors = dev_descriptors();
    let brute = descriptor_named(&descriptors, "cannon_brute");
    let mesh = brute.mesh.as_ref().expect("the cannon brute has a mesh");
    assert!(
        compose_attachments(brute, mesh).is_empty(),
        "a muzzleSocket entry mounts nothing"
    );
    let weapons = brute.behavior.as_ref().unwrap().attack_weapons();
    assert_eq!(
        weapons,
        ["arm_cannon"],
        "every attack fires the modal cannon"
    );
    assert_eq!(
        mesh.mounts.as_ref().map(Vec::len),
        Some(1),
        "one entry for the one cannon"
    );

    let mut store = HitZoneStore::new();
    store.insert_from_load(
        &mesh.model,
        &dev_content_root(),
        ModelLoadWarningOwner::GameSide,
    );
    assert_eq!(
        npc_muzzle_mount(brute, "arm_cannon", &store),
        Some(MuzzleMount::BodySocket("cannon_tip"))
    );
    assert_eq!(
        npc_muzzle_mount(brute, "arm_cannon", &HitZoneStore::new()),
        None,
        "no body loaded, no muzzle"
    );
}

// The brute's attack leaves from the raised cannon: at the release's first
// tick (`smash_strike` at time 0, the pose `smash_windup` ends on) the barrel,
// `cannon_tip`'s local +Y, points within 35 degrees of the model's +Z front and
// near level. The mutant has no shoot clip; `punch` points the cannon 41 degrees
// off front and 40 down at its strike, so the fixture does not use it.
#[test]
fn cannon_brute_attack_clip_points_the_cannon_forward_at_the_shot() {
    use glam::Vec3;
    use postretro_model::mount::resolve_socket_frame;

    let descriptors = dev_descriptors();
    let brute = descriptor_named(&descriptors, "cannon_brute");
    let mesh = brute.mesh.as_ref().unwrap();
    let strike = mesh
        .animations
        .get("smash_strike")
        .expect("the release plays the smash_strike state");
    let frame = resolve_socket_frame(
        &content_path(&dev_content_root(), &mesh.model),
        &strike.clip,
        "cannon_tip",
        0.0,
    )
    .expect("cannon_tip resolves under the strike clip");
    let barrel = frame.matrix.y_axis.truncate().normalize();
    let from_front = barrel.dot(Vec3::Z).clamp(-1.0, 1.0).acos().to_degrees();
    assert!(
        from_front < 35.0,
        "the barrel points {from_front:.0} degrees off the front at the shot: {barrel}"
    );
    assert!(
        barrel.y.abs() < 0.35,
        "the barrel is near level at the shot: {barrel}"
    );
}
