// Tests: which glow each instance shows and on which clock, through the stage
// the frame loop runs. Limits are in `limiter_tests.rs`.
// See: context/lib/rendering_pipeline.md §9

use postretro_entities::components::inventory::Inventory;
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
    assert_eq!(stage.in_hand(), None);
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

// Regression: steering restarted the glow a travel variant takes from its
// base, so a pulse on `run` never played through on an NPC that kept turning.
#[test]
fn a_looping_states_glow_carries_on_through_its_travel_variants() {
    let glow = || Some(ramp(4.0, None));
    let mut stage = Stage::unlimited(vec![]);
    let npc = stage.spawn_mesh(animated(&[
        ("run", glow()),
        ("run_left", glow()),
        ("run_right", glow()),
        ("run_backward", Some(ramp(2.0, None))),
        ("walk", glow()),
        ("idle", None),
    ]));
    let enter = |stage: &mut Stage, state: &str| {
        switch_animation_state(&mut stage.registry, npc, state);
        stage.frame();
        stage.body(npc)
    };
    stage.frame();
    for (turn, state) in ["run_left", "run_right", "run", "run_left"]
        .iter()
        .enumerate()
    {
        stage.frames(29);
        near(enter(&mut stage, state), (turn + 1) as f32 * 0.125);
    }

    // Anything else is a new state: a variant with its own glow, another base,
    // or a return from a state with none.
    for state in ["run_backward", "run", "walk", "run"] {
        assert_eq!(enter(&mut stage, state), 0.0, "{state}");
        stage.frames(30);
    }
    enter(&mut stage, "idle");
    assert_eq!(enter(&mut stage, "run_left"), 0.0, "left and returned");
}

// A one-shot's variant starts its clip over, so its glow does too; so does a
// clip restarted in place.
#[test]
fn a_one_shot_or_restarted_states_glow_starts_over() {
    use postretro_entities::components::mesh::restart_animation_clip;
    let mut stage = Stage::unlimited(vec![]);
    let mut mesh = animated(&[
        ("strike", Some(ramp(2.0, None))),
        ("strike_left", Some(ramp(2.0, None))),
    ]);
    for state in mesh.animation.as_mut().unwrap().states.values_mut() {
        state.looping = false;
    }
    let npc = stage.spawn_mesh(mesh);
    stage.frames(31);
    near(stage.body(npc), 0.25);
    switch_animation_state(&mut stage.registry, npc, "strike_left");
    stage.frame();
    assert_eq!(stage.body(npc), 0.0);
    stage.frames(30);
    near(stage.body(npc), 0.25);
    restart_animation_clip(&mut stage.registry, npc, "strike_left");
    stage.frame();
    assert_eq!(stage.body(npc), 0.0);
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
    let held = |stage: &Stage| stage.in_hand().unwrap().strength();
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
    assert_eq!(stage.in_hand(), None);
    stage.edit::<Inventory>(pawn, |inventory| inventory.active_slot = 0);
    stage.frame();
    near(held(&stage), 0.75 + DT as f32 / 2.0);
}

/// An NPC equipped with the heat weapon named `name`, overheated.
fn overheated_npc(stage: &mut Stage, name: &str) -> EntityId {
    use postretro_entities::{NpcEquipmentItems, NpcEquipmentSpawn};
    let npc = stage.spawn_mesh(MeshComponent::stateless(DARK_MODEL.to_owned()));
    let items = NpcEquipmentItems {
        carried_weapons: vec![name.to_owned()],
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
    let descriptor = stage.descriptor(name);
    let hot = stage.ai.carry_weapon(npc, name, &descriptor);
    hot.heat.as_mut().unwrap().overheated = true;
    npc
}

// An NPC's rig may give a weapon no holster, so putting it away unmounts it.
#[test]
fn an_npcs_overheated_glow_resumes_after_the_weapon_was_unmounted() {
    let mut stage = Stage::unlimited(vec![heat_weapon("blaster", Some(ramp(2.0, Some(1))))]);
    let npc = overheated_npc(&mut stage, "blaster");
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

// Regression: a settled death drops the NPC's live weapon while the corpse
// still holds the model, and the gun snapped to cold.
#[test]
fn a_dead_npcs_weapon_keeps_the_glow_it_had() {
    let mut stage = Stage::unlimited(vec![heat_weapon("blaster", None)]);
    let npc = overheated_npc(&mut stage, "blaster");
    let blaster = stage.descriptor("blaster");
    let hot = stage.ai.carry_weapon(npc, "blaster", &blaster);
    let heat = hot.heat.as_mut().unwrap();
    (heat.heat, heat.overheated) = (75.0, false);
    stage.edit::<MeshComponent>(npc, |mesh| {
        mesh.attachments = vec![mounted("hand", MODEL, "blaster")];
    });
    stage.frame();
    assert_eq!(stage.mount(npc, 0), 0.75);
    stage.ai = postretro_ai::AiRuntime::new();
    stage.frames(3);
    assert_eq!(stage.mount(npc, 0), 0.75);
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
        mounts: Some(mounts),
        ..mesh_descriptor(DARK_MODEL)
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
        weapon("beacon", Some(UnchargedGlow::Plain(steady(0.75)).into())),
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
        assert_eq!(stage.in_hand().unwrap().strength(), strength);
    }
}

#[test]
fn a_holstered_weapon_glows_by_its_own_state() {
    let mut stage = Stage::unlimited(vec![heat_weapon("blaster", None), ammo_weapon("bolter")]);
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
    drained.magazine = 5;
    stage.frame();
    assert_eq!(stage.mount(npc, 0), 0.75);
    assert_eq!(stage.mount(npc, 1), 0.25);
    assert_eq!(stage.glow.mount(npc, 2), None, "a base attachment");
}

#[test]
fn a_weapon_in_the_world_shows_its_mesh_glow_or_its_weapon_glow_at_rest() {
    let mut stage = Stage::unlimited(vec![ammo_weapon("bolter")]);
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
    assert_eq!(stage.body(dropped), 1.0, "a full magazine");
    assert_eq!(stage.body(dressed), 0.5);
    assert_eq!(
        stage.glow.body(bolt),
        None,
        "a projectile is not its weapon"
    );
}

// Regression: a display copy carries no provenance, so a weapon lying in the
// world showed no `weapon.glow` on a client.
#[test]
fn a_clients_copy_of_a_weapon_in_the_world_glows_as_the_hosts_does() {
    let mut bolter = ammo_weapon("bolter");
    bolter.mesh = Some(mesh_descriptor(MODEL));
    let mut dressed = ammo_weapon("dressed");
    dressed.mesh = Some(postretro_entities::MeshDescriptor {
        glow: Some(steady(0.5)),
        ..mesh_descriptor(MODEL)
    });
    let mut stage = Stage::client(vec![bolter, dressed]);
    let lying = stage.display_copy(1, "descriptor:bolter");
    let dressed = stage.display_copy(2, "descriptor:dressed");
    for id in [lying, dressed] {
        assert!(
            stage
                .registry
                .get_component::<DescriptorProvenance>(id)
                .is_err()
        );
    }
    stage.frame();
    assert_eq!(stage.body(lying), 1.0, "a full magazine");
    assert_eq!(stage.body(dressed), 0.5);
}

#[test]
fn a_clients_copy_of_a_pawn_or_a_projectile_is_not_taken_for_its_weapon() {
    let mut bolter = ammo_weapon("bolter");
    bolter.mesh = Some(mesh_descriptor(MODEL));
    let mut stage = Stage::client(vec![bolter]);
    let pawn = stage.display_copy(1, "pawn:bolter");
    let bolt = stage.display_copy(2, "projectile:bolter");
    let lying = stage.display_copy(3, "descriptor:bolter");
    stage.frame();
    assert_eq!(stage.glow.body(pawn), None);
    assert_eq!(stage.glow.body(bolt), None);
    assert_eq!(stage.body(lying), 1.0, "the class alone tells them apart");
}

// An unresolved mount emits no draw, so the draws after it no longer sit at
// their attachment's index.
#[test]
fn each_draw_carries_the_glow_resolved_for_it() {
    use crate::scripting_systems::hit_zones::HitZoneStore;
    use crate::scripting_systems::mesh_anim::MeshClipTables;
    use crate::scripting_systems::mesh_render::MeshRenderCollector;
    use crate::scripting_systems::viewmodel_render::ViewmodelDraw;
    use postretro_entities::components::mesh::AttachmentBinding;

    let plain = |name, strength| {
        let glow = UnchargedGlow::Plain(steady(strength)).into();
        weapon(name, Some(glow))
    };
    let mut stage = Stage::unlimited(vec![
        plain("blaster", 0.5),
        plain("bolter", 0.75),
        plain("lance", 0.9),
    ]);
    let mut mesh = MeshComponent::stateless(MODEL.to_owned());
    mesh.glow = Some(steady(0.25));
    mesh.attachments = vec![
        mounted("missing", MODEL, "blaster"),
        MeshAttachment {
            binding: AttachmentBinding::Rigid(glam::Mat4::IDENTITY),
            ..mounted("hip", MODEL, "bolter")
        },
    ];
    let npc = stage.spawn_mesh(mesh);
    let pawn = stage.spawn_pawn();
    stage.give(pawn, 0, "lance");
    stage.frame();
    assert_eq!(
        stage.mount(npc, 0),
        0.5,
        "resolved, though it draws nothing"
    );

    let mut collector = MeshRenderCollector::new();
    collector.collect_with_mirror(
        &stage.registry,
        &crate::runtime_movers::tests::single_cell_world(Default::default()),
        &postretro_visibility::VisibleCells::DrawAll,
        None,
        1.0,
        stage.time,
        &MeshClipTables::new(),
        glam::Vec3::ZERO,
        &HitZoneStore::new(),
        &mut Default::default(),
        &stage.glow,
    );
    collector.collect_viewmodel(
        ViewmodelDraw {
            model: MODEL,
            transform: glam::Mat4::IDENTITY,
            seed: pawn.to_raw(),
            action: Default::default(),
            glow: stage.in_hand(),
            arms: None,
        },
        &HitZoneStore::new(),
        &mut Default::default(),
    );
    let drawn: Vec<(&str, bool, Option<f32>)> = collector
        .instances()
        .iter()
        .map(|instance| {
            (
                instance.model.as_str(),
                instance.presentation.is_viewmodel(),
                instance.glow.map(PresentedGlow::strength),
            )
        })
        .collect();
    assert_eq!(
        drawn,
        [
            (MODEL, false, Some(0.25)),
            (MODEL, false, Some(0.75)),
            (DARK_MODEL, false, None),
            (MODEL, true, Some(0.9)),
        ],
        "the NPC, its one bound mount, the pawn's body, the viewmodel"
    );
}

// Regression: a suspend kept every start time while the next install restarted
// the clock, so a glow waited out the old level's age.
#[test]
fn a_platform_suspend_forgets_the_levels_glows() {
    let mut stage = Stage::unlimited(vec![]);
    let mut mesh = MeshComponent::stateless(MODEL.to_owned());
    mesh.glow = Some(ramp(1.0, Some(1)));
    let prop = stage.spawn_mesh(mesh);
    stage.frames(31);
    near(stage.body(prop), 0.5);

    let mut app = crate::startup::lifecycle::tests::test_app();
    let mut swap = |app: &mut crate::App| {
        std::mem::swap(&mut stage.glow, &mut app.presentation.model_glow);
    };
    swap(&mut app);
    app.suspend_platform();
    swap(&mut app);
    assert_eq!(stage.glow.body(prop), None);
    stage.time = 0.0;
    stage.frames(31);
    near(stage.body(prop), 0.5);
}

// A glow resolved after the light bridge packs, or after the draws are
// collected, shows a frame late, and one never settled drops the limiter's
// history. Nothing else in the suite runs the frame loop's own order.
#[test]
fn the_frame_resolves_glows_before_the_lights_and_draws_that_read_them() {
    let stripped = |source: &str| -> String {
        source
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect()
    };
    let frame_loop = stripped(&crate::frame_loop::source::redraw_in_execution_order());
    let order = [
        // Every source of shots: an empty one heats nothing and says nothing.
        "shots: FrameShots {
            weapon: &outcome.weapon_script_events,
            ai: &outcome.ai_events,
            observed: &app.observer_weapon_cues,
        },",
        "GlowStage {",
        "state.light_bridge.update(",
        "state.mesh_render.collect_with_mirror(",
        "&state.model_glow,",
        "state.mesh_render.collect_viewmodel(",
        "state.model_glow.first_person(viewmodel.seed)",
        "renderer.render_frame_indirect(",
        "state.model_glow.finish_presentation(presented);",
    ]
    .map(|needle| {
        let needle = stripped(needle);
        assert_eq!(frame_loop.matches(&needle).count(), 1, "one `{needle}`");
        frame_loop.find(&needle).unwrap()
    });
    assert!(order.is_sorted(), "{order:?}");
}

#[test]
fn a_reloaded_weapon_glow_shows_on_the_next_frame() {
    let plain = |strength| {
        weapon(
            "beacon",
            Some(UnchargedGlow::Plain(steady(strength)).into()),
        )
    };
    let mut stage = Stage::unlimited(vec![plain(0.25)]);
    let pawn = stage.spawn_pawn();
    stage.give(pawn, 0, "beacon");
    stage.frame();
    assert_eq!(stage.in_hand().unwrap().strength(), 0.25);
    stage.content.replace_entity_types(vec![plain(0.75)]);
    stage.frame();
    assert_eq!(stage.in_hand().unwrap().strength(), 0.75);
    stage
        .content
        .replace_entity_types(vec![weapon("beacon", None)]);
    stage.frame();
    assert_eq!(stage.in_hand(), None);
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
        ammo_weapon("bolter"),
        super::visual_heat_tests::warming("rifle", super::visual_heat_tests::RIFLE),
    ]);
    let pawn = stage.spawn_pawn();
    let blaster = stage.give(pawn, 0, "blaster");
    stage.edit::<MeshComponent>(pawn, |mesh| {
        mesh.attachments = vec![
            mounted("hand", MODEL, "blaster"),
            mounted("back", MODEL, "rifle"),
        ];
    });
    let mut npc = animated(&[("idle", None), ("attack", Some(ramp(1.0, None)))]);
    npc.glow = Some(ramp(1.0, None));
    stage.spawn_mesh(npc);
    let dropped = stage.spawn_mesh(MeshComponent::stateless(MODEL.to_owned()));
    stage.provenance(dropped, "bolter", DescriptorSpawnPath::MapPlacement);
    let armed = overheated_npc(&mut stage, "blaster");
    stage.edit::<MeshComponent>(armed, |mesh| {
        mesh.attachments = vec![mounted("hand", MODEL, "blaster")];
    });
    let rocket = super::limiter_tests::fire_rocket(&mut stage, MODEL, ramp(1.0, None));
    stage.set_heat(blaster, 100.0, true);
    let shots = [super::visual_heat_tests::shot(pawn, "rifle")];
    let firing = FrameShots {
        weapon: &shots,
        ..Default::default()
    };
    stage.frame_firing(firing);
    stage.frames(5);
    assert!(stage.glow.mount(armed, 0).is_some(), "an armed NPC");
    assert!(stage.mount(pawn, 1) > 0.0, "a weapon that has fired");
    assert!(
        stage.glow.followed().contains_key(&rocket),
        "a light that follows"
    );

    let probe = crate::alloc_probe::AllocSnapshot::arm();
    stage.frame_firing(firing);
    stage.frames(120);
    assert_eq!(probe.allocs_since(), 0);
    let control = crate::alloc_probe::AllocSnapshot::arm();
    std::hint::black_box(Box::new(7_u64));
    assert!(control.allocs_since() >= 1, "the probe counts");
}

// Each glows by a clock its entity's id offsets, and past a seam that is another id.
#[test]
fn a_looping_glow_keeps_its_phase_through_a_swap() {
    let mut stage = Stage::unlimited(vec![]);
    let mut mesh = MeshComponent::stateless(MODEL.to_owned());
    mesh.glow = Some(ramp(1.0, None));
    let first = stage.spawn_mesh(mesh.clone());
    stage.frame();
    let mut glowing = first;
    // Again, as a player who walks on through another seam does.
    for _ in 0..2 {
        let before = stage.body(glowing);
        let heir = stage.spawn_mesh(mesh.clone());
        stage.registry.despawn(glowing).unwrap();
        stage.glow.pass_to(&Heirs::new([(glowing, heir)]));
        stage.frame();
        let moved = (stage.body(heir) - before).rem_euclid(1.0);
        near(moved, DT as f32);
        glowing = heir;
    }
}
