// Tests: which glow each instance shows and on which clock, through the stage
// the frame loop runs. Limits are in `limiter_tests.rs`.
// See: context/lib/rendering_pipeline.md §9

use postretro_entities::components::mesh::{MeshAttachment, switch_animation_state};
use postretro_test_log_capture::LogCapture;

use super::glow_test_fixtures::*;
use super::*;

fn near(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 2e-3, "{actual} != {expected}");
}

#[test]
fn a_model_that_declares_no_glow_has_none() {
    let mut stage = Stage::new(vec![weapon("plain", None)]);
    let prop = stage.spawn_mesh(MeshComponent::stateless(MODEL.to_owned()));
    let npc = stage.spawn_mesh(animated(&[("idle", None)]));
    stage.edit::<MeshComponent>(npc, |mesh| {
        mesh.attachments = vec![
            mounted("hand", MODEL, "plain"),
            MeshAttachment::unresolved("belt".to_owned(), MODEL.to_owned()),
        ];
    });
    let pawn = stage.spawn_pawn();
    stage.give(pawn, 0, "plain");
    stage.frame();
    for id in [prop, npc, pawn] {
        assert_eq!(stage.glow.body(id), None);
    }
    assert_eq!(stage.glow.mount(npc, 0), None);
    assert_eq!(stage.glow.mount(npc, 1), None);
    assert_eq!(stage.glow.first_person(), None);
    assert!(stage.glow.followed().is_empty());
}

#[test]
fn a_state_glow_runs_from_entry_and_falls_back_to_the_mesh_glow() {
    let mut stage = Stage::unlimited(vec![]);
    let mut mesh = animated(&[("idle", None), ("attack", Some(ramp(2.0, None)))]);
    mesh.glow = Some(steady(0.25));
    let npc = stage.spawn_mesh(mesh);
    stage.frames(30);
    assert_eq!(stage.body(npc), 0.25);

    // A state entered this tick starts its glow on this frame, twice.
    for _ in 0..2 {
        switch_animation_state(&mut stage.registry, npc, "attack");
        stage.frame();
        assert_eq!(stage.body(npc), 0.0, "the first frame reads its start");
        stage.frames(60);
        near(stage.body(npc), 0.5);
        switch_animation_state(&mut stage.registry, npc, "idle");
        stage.frame();
        assert_eq!(stage.body(npc), 0.25);
        stage.frames(10);
    }

    let spawned = stage.spawn_mesh(animated(&[("attack", Some(ramp(2.0, None)))]));
    stage.frame();
    assert_eq!(stage.body(spawned), 0.0, "spawned in the state");
    stage.frames(30);
    near(stage.body(spawned), 0.25);
}

#[test]
fn a_state_with_no_glow_beside_one_that_glows_presents_the_authored_glow() {
    let mut stage = Stage::new(vec![]);
    let npc = stage.spawn_mesh(animated(&[("idle", None), ("attack", Some(steady(0.0)))]));
    stage.frame();
    assert_eq!(stage.body(npc), AUTHORED_GLOW.strength);
}

#[test]
fn a_finite_mesh_glow_runs_once_from_the_spawn() {
    let mut stage = Stage::unlimited(vec![]);
    stage.frames(17);
    let mut mesh = MeshComponent::stateless(MODEL.to_owned());
    mesh.glow = Some(ramp(1.0, Some(1)));
    let prop = stage.spawn_mesh(mesh);
    stage.frame();
    assert_eq!(stage.body(prop), 0.0);
    stage.frames(30);
    near(stage.body(prop), 0.5);
    stage.frames(90);
    assert_eq!(stage.body(prop), 1.0, "holds its last sample");
}

#[test]
fn looping_instances_differ_in_phase_and_each_keeps_its_own() {
    let mut stage = Stage::unlimited(vec![]);
    let mut mesh = MeshComponent::stateless(MODEL.to_owned());
    mesh.glow = Some(ramp(1.0, None));
    let (a, b) = (stage.spawn_mesh(mesh.clone()), stage.spawn_mesh(mesh));
    let apart = |stage: &Stage| (stage.body(b) - stage.body(a)).rem_euclid(1.0);
    stage.frame();
    let (first, began) = (apart(&stage), stage.body(a));
    assert!(first > 0.01 && first < 0.99, "{first}");
    for frame in 1..=100 {
        stage.frame();
        near(apart(&stage), first);
        let expected = (began + frame as f32 * DT as f32).fract();
        near((stage.body(a) - expected + 0.5).rem_euclid(1.0), 0.5);
    }
}

#[test]
fn an_overheated_glow_starts_when_the_latch_sets_each_time() {
    let mut stage = Stage::unlimited(vec![heat_weapon("blaster", Some(ramp(2.0, Some(1))))]);
    let pawn = stage.spawn_pawn();
    let weapon = stage.give(pawn, 0, "blaster");
    let held = |stage: &Stage| stage.glow.first_person().unwrap().strength();
    stage.frames(40);
    for _ in 0..2 {
        stage.set_heat(weapon, 50.0, false);
        stage.frame();
        assert_eq!(held(&stage), 0.5);
        stage.set_heat(weapon, 100.0, true);
        stage.frame();
        assert_eq!(held(&stage), 0.0, "the latch set on this frame");
        stage.frames(60);
        near(held(&stage), 0.5);
    }

    // Put away while latched, it resumes where the latch has it.
    stage.edit::<Inventory>(pawn, |inventory| inventory.active_slot = 1);
    stage.frames(30);
    assert_eq!(stage.glow.first_person(), None);
    stage.edit::<Inventory>(pawn, |inventory| inventory.active_slot = 0);
    stage.frame();
    near(held(&stage), 0.75 + DT as f32 / 2.0);
}

// An NPC's rig may give a weapon no holster, so putting it away unmounts it.
#[test]
fn an_npcs_overheated_glow_resumes_after_the_weapon_was_unmounted() {
    use postretro_entities::{NpcEquipmentItems, NpcEquipmentSpawn};
    let mut stage = Stage::unlimited(vec![heat_weapon("blaster", Some(ramp(2.0, Some(1))))]);
    let npc = stage.spawn_mesh(MeshComponent::stateless(DARK_MODEL.to_owned()));
    let items = NpcEquipmentItems {
        carried_weapons: vec!["blaster".to_owned()],
        ..Default::default()
    };
    let spawn = NpcEquipmentSpawn {
        draw_seed: 0,
        key: None,
        spawner: None,
    };
    stage
        .registry
        .install_npc_equipment(npc, items, spawn)
        .unwrap();
    let blaster = stage.descriptor("blaster");
    let hot = stage.ai.carry_weapon(npc, "blaster", &blaster);
    hot.heat.as_mut().unwrap().overheated = true;
    let mount = |stage: &mut Stage, attachments| {
        stage.edit::<MeshComponent>(npc, |mesh| mesh.attachments = attachments);
    };
    mount(&mut stage, vec![mounted("hand", MODEL, "blaster")]);
    stage.frame();
    assert_eq!(stage.mount(npc, 0), 0.0, "the latch set on this frame");
    mount(&mut stage, vec![]);
    stage.frames(59);
    mount(&mut stage, vec![mounted("hand", MODEL, "blaster")]);
    stage.frame();
    near(stage.mount(npc, 0), 0.5);
}

/// A body with a hand socket, and pawn descriptors that mount `MODEL` there for
/// both weapons.
fn mount_content(weapons: Vec<postretro_entities::EntityTypeDescriptor>) -> Stage {
    use postretro_entities::data_descriptors::MountDescriptor;
    let mut player = weapon("player", None);
    player.weapon = None;
    let mounts = weapons
        .iter()
        .map(|weapon| MountDescriptor {
            item: weapon.canonical_name.clone().unwrap(),
            attachments: Some([("hand".to_owned(), MODEL.to_owned())].into()),
            muzzle_socket: None,
            holstered: None,
        })
        .collect();
    player.mesh = Some(postretro_entities::MeshDescriptor {
        model: DARK_MODEL.to_owned(),
        shadow_only: false,
        attachments: Default::default(),
        shadow_bias_scale: 1.0,
        animations: Default::default(),
        default_state: None,
        locomotion: None,
        mounts: Some(mounts),
        glow: None,
    });
    let mut descriptors = weapons;
    descriptors.push(player);
    Stage::unlimited(descriptors)
}

fn loaded_models() -> crate::scripting_systems::hit_zones::HitZoneStore {
    use crate::scripting_systems::hit_zones::{HitZoneStore, ModelHitZones};
    use postretro_model::gltf_loader::SocketBinding;
    let zones = |sockets: &[&str]| {
        ModelHitZones::for_test(
            std::sync::Arc::new(Default::default()),
            Default::default(),
            Vec::new(),
            sockets
                .iter()
                .map(|socket| {
                    let rest = SocketBinding::RigidRest(glam::Mat4::IDENTITY);
                    ((*socket).to_owned(), rest)
                })
                .collect(),
            None,
            Vec::new(),
            Default::default(),
        )
    };
    let mut store = HitZoneStore::new();
    store.insert_for_test(ModelHandle::from(DARK_MODEL), zones(&["hand"]));
    store.insert_for_test(ModelHandle::from(MODEL), zones(&[]));
    store
}

// The two weapons share a socket and a model, so nothing but the weapon's name
// tells the mount apart.
#[test]
fn switching_weapons_that_share_a_mount_changes_the_glow_on_that_frame() {
    let mut stage = mount_content(vec![
        heat_weapon("blaster", None),
        weapon("beacon", Some(WeaponGlowDescriptor::Plain(steady(0.75)))),
    ]);
    let store = loaded_models();
    let pawn = stage.spawn_pawn();
    let blaster = stage.give(pawn, 0, "blaster");
    stage.give(pawn, 1, "beacon");
    stage.set_heat(blaster, 50.0, false);
    for (slot, strength) in [(0, 0.5), (1, 0.75), (0, 0.5)] {
        stage.edit::<Inventory>(pawn, |inventory| inventory.active_slot = slot);
        assert!(crate::netcode::synchronize_weapon_attachment_for_pawn(
            &mut stage.registry,
            pawn,
            &stage.content.entities,
            &store,
        ));
        stage.frame();
        assert_eq!(stage.mount(pawn, 0), strength, "third person");
        assert_eq!(stage.glow.first_person().unwrap().strength(), strength);
    }
}

#[test]
fn a_holstered_weapon_glows_by_its_own_state() {
    let mut stage = Stage::unlimited(vec![heat_weapon("blaster", None), cell_weapon("bolter")]);
    let npc = stage.spawn_mesh(MeshComponent::stateless(DARK_MODEL.to_owned()));
    stage.edit::<MeshComponent>(npc, |mesh| {
        mesh.attachments = vec![
            mounted("hand", MODEL, "blaster"),
            mounted("hip", MODEL, "bolter"),
            MeshAttachment::unresolved("back".to_owned(), MODEL.to_owned()),
        ];
    });
    let (blaster, bolter) = (stage.descriptor("blaster"), stage.descriptor("bolter"));
    let hot = stage.ai.carry_weapon(npc, "blaster", &blaster);
    hot.heat.as_mut().unwrap().heat = 75.0;
    let drained = stage.ai.carry_weapon(npc, "bolter", &bolter);
    drained.cell.as_mut().unwrap().charge = 5.0;
    stage.frame();
    assert_eq!(stage.mount(npc, 0), 0.75);
    assert_eq!(stage.mount(npc, 1), 0.25);
    assert_eq!(stage.glow.mount(npc, 2), None, "a base attachment");
}

#[test]
fn a_weapon_in_the_world_shows_its_mesh_glow_or_its_weapon_glow_at_rest() {
    let mut stage = Stage::unlimited(vec![cell_weapon("bolter")]);
    let mut spawn = |glow, path| {
        let mut mesh = MeshComponent::stateless(MODEL.to_owned());
        mesh.glow = glow;
        let id = stage.spawn_mesh(mesh);
        stage.provenance(id, "bolter", path);
        id
    };
    let dropped = spawn(None, DescriptorSpawnPath::MapPlacement);
    let dressed = spawn(Some(steady(0.5)), DescriptorSpawnPath::MapPlacement);
    let bolt = spawn(None, DescriptorSpawnPath::ProjectilePresentation);
    stage.frame();
    assert_eq!(stage.body(dropped), 1.0, "a full cell");
    assert_eq!(stage.body(dressed), 0.5);
    assert_eq!(
        stage.glow.body(bolt),
        None,
        "a projectile is not its weapon"
    );
}

#[test]
fn a_reloaded_weapon_glow_shows_on_the_next_frame() {
    let plain = |strength| {
        weapon(
            "beacon",
            Some(WeaponGlowDescriptor::Plain(steady(strength))),
        )
    };
    let mut stage = Stage::unlimited(vec![plain(0.25)]);
    let pawn = stage.spawn_pawn();
    stage.give(pawn, 0, "beacon");
    stage.frame();
    assert_eq!(stage.glow.first_person().unwrap().strength(), 0.25);
    stage.content.replace_entity_types(vec![plain(0.75)]);
    stage.frame();
    assert_eq!(stage.glow.first_person().unwrap().strength(), 0.75);
    stage
        .content
        .replace_entity_types(vec![weapon("beacon", None)]);
    stage.frame();
    assert_eq!(stage.glow.first_person(), None);
}

#[test]
fn a_glow_its_model_cannot_show_warns_once_a_level() {
    let mut stage = Stage::new(vec![]);
    let warnings = |capture: &LogCapture| {
        capture
            .records()
            .iter()
            .filter(|record| record.message.contains("none of its materials glow"))
            .count()
    };
    let spawn = |stage: &mut Stage| {
        for model in [DARK_MODEL, DARK_MODEL, MODEL, UNLOADED_MODEL] {
            let mut mesh = MeshComponent::stateless(model.to_owned());
            mesh.glow = Some(steady(1.0));
            stage.spawn_mesh(mesh);
        }
    };
    let capture = LogCapture::start();
    spawn(&mut stage);
    stage.frames(5);
    assert_eq!(warnings(&capture), 1);
    stage.glow.clear();
    stage.frames(5);
    assert_eq!(warnings(&capture), 2, "the next level reports it again");
}

// Runs every frame of every level, so a level that has settled allocates
// nothing, whatever its glows do.
#[test]
fn a_settled_frame_allocates_nothing() {
    let mut stage = Stage::new(vec![
        heat_weapon("blaster", Some(ramp(1.0, None))),
        cell_weapon("bolter"),
    ]);
    let pawn = stage.spawn_pawn();
    let blaster = stage.give(pawn, 0, "blaster");
    stage.edit::<MeshComponent>(pawn, |mesh| {
        mesh.attachments = vec![mounted("hand", MODEL, "blaster")];
    });
    let mut npc = animated(&[("idle", None), ("attack", Some(ramp(1.0, None)))]);
    npc.glow = Some(ramp(1.0, None));
    stage.spawn_mesh(npc);
    let dropped = stage.spawn_mesh(MeshComponent::stateless(MODEL.to_owned()));
    stage.provenance(dropped, "bolter", DescriptorSpawnPath::MapPlacement);
    super::limiter_tests::fire_rocket(&mut stage, MODEL, ramp(1.0, None));
    stage.set_heat(blaster, 100.0, true);
    stage.frames(5);

    let probe = crate::alloc_probe::AllocSnapshot::arm();
    stage.frames(120);
    assert_eq!(probe.allocs_since(), 0);
    let control = crate::alloc_probe::AllocSnapshot::arm();
    std::hint::black_box(Box::new(7_u64));
    assert!(control.allocs_since() >= 1, "the probe counts");
}
