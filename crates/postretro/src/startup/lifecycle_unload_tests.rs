//! Level unload and reinstall tests: what unload keeps, what it releases, and
//! that a reinstall carries no residue.
//! See: context/lib/boot_sequence.md §4

use super::lifecycle_install_presentation::LevelSounds;
use super::lifecycle_test_fixtures::*;
use super::*;

use std::collections::BTreeMap;

use postretro_entities::{NamedReaction, PrimitiveDescriptor, ReactionDescriptor};
use postretro_entities::{SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue, Transform};
use postretro_foundation::{
    DrawRange, ModMapEntry, ParticleBlend, ParticleEffect, ParticleLayer, WeaponClipAction,
};
use postretro_model::anim::{ActionLayerMask, Loop, PosedModel};
use postretro_model::fade_store::FadeOwner;
use postretro_model::pose_modifier::PoseModifierStack;
use postretro_model::sample_params::{
    ActionCapture, ActionSample, ActionSource, ClipSample, FadeCaptures, MeshSampleParams,
};
use postretro_model::skeleton::Skeleton;
use postretro_sim::particle_pool::EffectThrow;
use postretro_test_log_capture::LogCapture;

use crate::weapon_actions::machine_test_fixtures::{player_descriptor, weapon};

const FIXTURE_MAP_B: &str = "fixture_map_b_combat_lab";

fn named_reaction(name: &str) -> NamedReaction {
    NamedReaction {
        name: name.to_string(),
        unnamed: false,
        descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
            primitive: "testPrimitive".to_string(),
            target: None,
            kind: None,
            tag: None,
            on_complete: None,
            args: serde_json::Value::Object(Default::default()),
        }),
    }
}

struct CpuFixture {
    name: &'static str,
    reaction_name: &'static str,
    light_tag: &'static str,
    fog_tag: &'static str,
    light_count: usize,
    fog_count: usize,
    triangle_count: usize,
}

fn install_cpu_fixture(app: &mut App, fixture: CpuFixture) {
    app.level = Some(level_world(fixture.name, fixture.triangle_count));
    let ctx = script_ctx(app);
    ctx.data_registry.borrow_mut().populate_level(
        vec![named_reaction(fixture.reaction_name)],
        Vec::new(),
        &[],
    );
    app.session
        .as_mut()
        .expect("test app session installed")
        .scripting
        .slot_accumulator_bindings
        .rebuild(&ctx);

    let lights = (0..fixture.light_count)
        .map(|i| map_light(fixture.light_tag, [i as f64, 2.0, 3.0]))
        .collect::<Vec<_>>();
    let fog_records = (0..fixture.fog_count)
        .map(|i| fog_record(fixture.fog_tag, i as f32 * 4.0))
        .collect::<Vec<_>>();
    {
        app.presentation.light_bridge.populate_from_level(
            &lights,
            &mut ctx.registry.borrow_mut(),
            0,
        );
        app.presentation
            .fog_volume_bridge
            .populate_from_level(&mut ctx.registry.borrow_mut(), &fog_records);
    }

    if let Some(world) = app.level.as_ref() {
        app.collision_world = crate::collision::CollisionWorld::from_level(world)
            .expect("fixture collision mesh is valid");
    }
}

#[test]
fn unload_level_preserves_slot_table_and_entity_type_registry() {
    let mut app = test_app();
    script_ctx(&app)
        .slot_table
        .borrow_mut()
        .insert_namespace(
            "test.global",
            vec![(
                "score".to_string(),
                SlotRecord::new(SlotSchema {
                    slot_type: SlotType::Number,
                    default: Some(SlotValue::Number(42.0)),
                    range: None,
                    persist: true,
                    readonly: false,
                    ownership: SlotOwnership::Mod,
                    network: postretro_entities::ReplicationScope::None,
                    per_owner: false,
                    accumulate: Some(postretro_foundation::IrNode::Input {
                        name: "@dt".to_string(),
                        owner: None,
                    }),
                }),
            )],
        )
        .unwrap();
    script_ctx(&app)
        .data_registry
        .borrow_mut()
        .upsert_entity_type(descriptor("global_grunt"));

    install_cpu_fixture(
        &mut app,
        CpuFixture {
            name: FIXTURE_MAP_A,
            reaction_name: "reactorWave",
            light_tag: "reactor_only",
            fog_tag: "reactor_fog",
            light_count: 1,
            fog_count: 1,
            triangle_count: 2,
        },
    );
    app.presentation.script_time = 12.5;
    app.presentation.anim_time = 3.25;
    app.session
        .as_mut()
        .expect("test app session installed")
        .presentation_cells
        .write(
            "level_panel".to_string(),
            "count".to_string(),
            SlotValue::Number(11.0),
        );
    assert!(
        !app.session
            .as_ref()
            .expect("test app session installed")
            .presentation_cells
            .snapshot()
            .is_empty()
    );
    assert!(
        !app.session
            .as_ref()
            .expect("test app session installed")
            .scripting
            .slot_accumulator_bindings
            .is_empty(),
        "level install must bind the declared accumulator"
    );

    let presentation_target = {
        let ctx = script_ctx(&app);
        let mut registry = ctx.registry.borrow_mut();
        let target = registry.spawn(Transform::default());
        registry.push_presentation_spawn(postretro_entities::PresentationSpawn {
            world_anchor: Vec3::ZERO,
            template: "old-level-number".into(),
            facts: BTreeMap::new(),
            presenter: None,
            lifetime_seconds: 1.0,
            motion: postretro_foundation::PresentationMotion::default(),
            fade: postretro_foundation::PresentationFade::default(),
            scatter_radius: 0.0,
        });
        target
    };
    {
        let session = app.session.as_mut().expect("test app session installed");
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        let _ = session.presentation_pool.advance_and_collect_inputs(
            &mut registry,
            0.0,
            glam::Mat4::IDENTITY,
            [800, 600],
            crate::presentation_pool::MotionPreference::Full,
        );
        session.presentation_pool.refresh_overlay(
            crate::presentation_pool::OverlayKind::DamagedEnemies,
            presentation_target,
            postretro_entities::PresentationTemplateHandle::from("old-level-overlay"),
            1.0,
            1,
            u64::from(presentation_target.to_raw()),
        );
        registry.push_presentation_spawn(postretro_entities::PresentationSpawn {
            world_anchor: Vec3::ZERO,
            template: "queued-old-level-number".into(),
            facts: BTreeMap::new(),
            presenter: None,
            lifetime_seconds: 1.0,
            motion: postretro_foundation::PresentationMotion::default(),
            fade: postretro_foundation::PresentationFade::default(),
            scatter_radius: 0.0,
        });
        assert!(
            session
                .client_overlay_facts
                .receive(postretro_net::wire::WireOverlayRoster {
                    revision: 91,
                    server_script_time: 1.0,
                    entries: Vec::new(),
                },)
        );
    }

    let slots_before = slot_snapshot(&app);
    script_ctx(&app)
        .data_registry
        .borrow_mut()
        .replace_maps(vec![ModMapEntry {
            id: "e1m1".to_string(),
            path: "maps/e1m1.prl".to_string(),
            name: "Entryway".to_string(),
            tags: vec!["campaign".to_string()],
            loading_tree: Vec::new(),
        }]);
    let data_before = {
        let ctx = script_ctx(&app);
        let data_registry = ctx.data_registry.borrow();
        (data_registry.entities.clone(), data_registry.maps.clone())
    };

    app.unload_level();

    assert_eq!(slot_snapshot(&app), slots_before);
    let data_after = {
        let ctx = script_ctx(&app);
        let data_registry = ctx.data_registry.borrow();
        (data_registry.entities.clone(), data_registry.maps.clone())
    };
    assert_eq!(data_after, data_before);
    assert!(app.boot_state == BootState::Frontend);
    assert!(app.level.is_none());
    assert!(
        app.session
            .as_ref()
            .expect("test app session installed")
            .scripting
            .slot_accumulator_bindings
            .is_empty(),
        "level unload must drop every bound accumulator program"
    );
    assert_eq!(app.presentation.script_time, 0.0);
    assert_eq!(app.presentation.anim_time, 0.0);
    assert!(
        app.session
            .as_ref()
            .expect("test app session installed")
            .presentation_cells
            .snapshot()
            .is_empty()
    );
    let session = app.session.as_ref().expect("test app session installed");
    assert_eq!(session.presentation_pool.live_counts(), (0, 0));
    assert_eq!(session.client_overlay_facts.revision(), None);
    assert!(
        session
            .scripting
            .script_ctx
            .registry
            .borrow_mut()
            .take_presentation_spawns()
            .is_empty(),
        "level unload must discard queued world presentation intake",
    );
}

// Regression: a frame-end removal from the old level could dispatch its
// carried kill event after the next level installed.
#[test]
fn unload_level_clears_pending_death_event_carryover() {
    let mut app = test_app();
    app.session
        .as_mut()
        .expect("test app session installed")
        .pending_death_events
        .push("oldLevelKill".to_string());

    app.unload_level();

    assert!(
        app.session
            .as_ref()
            .expect("test app session installed")
            .pending_death_events
            .is_empty(),
        "level unload must discard deferred death events from the old level",
    );
}

// A pose kept past its level would draw on whichever body reuses the entity's seed.
#[test]
fn unload_level_drops_the_captured_fade_poses() {
    let mut app = test_app();
    let fades = &mut app.presentation.fade_poses;
    let clip = ClipSample {
        clip_index: 0,
        time: 0.0,
        loop_policy: Loop::Clamp,
    };
    let fading = |from| ActionSample {
        from,
        to: ActionSource::Base,
        weight: 0.5,
    };
    let sample = MeshSampleParams {
        primary: clip,
        fade: None,
        action: Some(fading(ActionSource::Snapshot {
            tag: 1,
            fallback: None,
        })),
    };
    let captures = FadeCaptures {
        base: None,
        action: Some(ActionCapture {
            tag: 1,
            previous: fading(ActionSource::Clip(clip)),
        }),
    };
    let model = PosedModel {
        skeleton: &Skeleton::default(),
        clips: &[],
        pose_stack: &PoseModifierStack::default(),
        action_mask: &ActionLayerMask::default(),
    };
    fades.collect(FadeOwner::Entity(7), &sample, &captures, Some(model));
    fades.end_collection();
    assert_eq!(fades.len(), 1, "a fade is running");

    app.unload_level();

    assert!(app.presentation.fade_poses.is_empty());
}

/// The warnings a modder reads about a weapon's clips come with the level, and with
/// the reload that brings the mistake.
#[test]
fn weapon_clips_are_checked_at_install_on_reload_and_afresh_after_unload() {
    let mut app = test_app();
    app.boot_state = BootState::Running;
    app.level = Some(level_world("raw_dev_level", 1));
    let install = |app: &mut App, state: &str| {
        let mut rifle = weapon("rifle", &[WeaponClipAction::Reload], |_| {});
        let clips = rifle.weapon.as_mut().unwrap().clips.as_mut().unwrap();
        clips.body.reload.as_mut().unwrap().state = state.to_owned();
        let ctx = script_ctx(app);
        let mut content = ctx.data_registry.borrow_mut();
        content.replace_entity_types(vec![rifle, player_descriptor(&["rifle"])]);
    };
    let warned = |logs: &LogCapture, state: &str| {
        let unknown = format!("declares no animation state `{state}`");
        let records = logs.records();
        let naming = records.iter().filter(|log| log.message.contains(&unknown));
        naming.count()
    };
    install(&mut app, "first");
    let logs = LogCapture::start();

    app.install_level_sounds(LevelSounds::Decoded(None));
    assert_eq!(warned(&logs, "first"), 1);
    app.rebuild_reactions_after_staged_commit();
    assert_eq!(warned(&logs, "first"), 1, "nothing new to say");
    install(&mut app, "second");
    app.rebuild_reactions_after_staged_commit();
    assert_eq!(warned(&logs, "second"), 1);

    app.unload_level();
    app.install_level_sounds(LevelSounds::Decoded(None));
    assert_eq!(warned(&logs, "second"), 2, "another level");
}

// Regression: unload left the streaming sessions alive, so the level's
// manifest and its retained file lived on until the next install.
#[test]
fn unload_level_releases_the_level_streaming_state() {
    use crate::lightmap_streaming::prl_test_fixture::StreamedLightmapPrl;
    use crate::render::LevelSetId;
    use crate::session::lightmap_residency::{LightmapLevelView, LightmapStreamingSession};
    use crate::streaming::load::LoadRank;

    let mut app = test_app();
    let prl = StreamedLightmapPrl::write();
    let world = prl.load();
    let view = LightmapLevelView::of(&world).expect("the fixture streams its lightmap");
    let manifest = std::sync::Arc::downgrade(view.manifest);
    let session = LightmapStreamingSession::new(view, None).unwrap();
    app.session
        .as_mut()
        .expect("test app session installed")
        .streaming
        .install_empty(LoadRank::Running, LevelSetId::for_test(1))
        .install_lightmap(session);
    app.level = Some(world);

    app.unload_level();

    assert!(app.running_level_streaming().is_none());
    assert!(
        manifest.upgrade().is_none(),
        "the manifest and its retained file are released at unload"
    );
}

#[test]
fn reinstall_after_unload_leaves_no_fixture_a_cpu_residue() {
    let mut app = test_app();

    install_cpu_fixture(
        &mut app,
        CpuFixture {
            name: FIXTURE_MAP_A,
            reaction_name: "reactorWave",
            light_tag: "reactor_only",
            fog_tag: "reactor_fog",
            light_count: 2,
            fog_count: 2,
            triangle_count: 2,
        },
    );
    assert_eq!(app.presentation.light_bridge.light_count(), 2);
    assert_eq!(app.presentation.fog_volume_bridge.entity_count(), 2);
    assert_eq!(app.collision_world.triangle_count(), 2);

    // A live particle, reusable drain scratch, and a final-tick request all
    // belong to the retiring level, even when the next install is immediate.
    {
        let session = app.session.as_mut().unwrap();
        let mut layer =
            ParticleLayer::new(ParticleBlend::Additive, "smoke", DrawRange::fixed(60_000.0));
        layer.burst = [1, 1];
        let effect = ParticleEffect {
            name: "puff".to_owned(),
            layers: [layer].into(),
        };
        app.presentation.particle_pool.throw(
            &EffectThrow {
                effect: &effect,
                point: glam::Vec3::ZERO,
                normal: glam::Vec3::Y,
                struck: false,
                shot: None,
                velocity: glam::Vec3::ZERO,
                tick: 0,
                order: 0,
                age: 0.0,
            },
            |_| Some(0),
        );
        assert_eq!(app.presentation.particle_pool.len(), 1);
        let request = postretro_foundation::ImpactParticleRequest {
            point: glam::Vec3::ZERO,
            normal: glam::Vec3::Y,
            direction: glam::Vec3::ZERO,
            radius: 0.0,
            target: postretro_foundation::ImpactTarget::World,
            mover: None,
            shot: Default::default(),
            tick: 0,
            order: 0,
            age_secs: 0.0,
        };
        app.presentation
            .impact_particle_requests
            .push(request.clone());
        session
            .scripting
            .script_ctx
            .registry
            .borrow_mut()
            .push_impact_particle_request(request);
    }

    app.unload_level();

    install_cpu_fixture(
        &mut app,
        CpuFixture {
            name: FIXTURE_MAP_B,
            reaction_name: "combatWave",
            light_tag: "combat_only",
            fog_tag: "combat_fog",
            light_count: 1,
            fog_count: 1,
            triangle_count: 1,
        },
    );

    {
        let session = app.session.as_mut().unwrap();
        assert!(app.presentation.particle_pool.is_empty());
        assert!(app.presentation.impact_particle_requests.is_empty());
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        let requests = &mut app.presentation.impact_particle_requests;
        registry.drain_impact_particle_requests_into(requests);
        assert!(
            requests.is_empty(),
            "the retiring request never reaches the new level"
        );
    }

    let ctx = script_ctx(&app);
    let data_registry = ctx.data_registry.borrow();
    assert_eq!(data_registry.reactions.len(), 1);
    assert_eq!(data_registry.reactions[0].name, "combatWave");
    assert!(
        data_registry
            .reactions
            .iter()
            .all(|r| r.name != "reactorWave"),
        "{FIXTURE_MAP_A} reaction leaked into {FIXTURE_MAP_B}"
    );
    drop(data_registry);

    assert_eq!(app.presentation.light_bridge.light_count(), 1);
    let light_id = app
        .presentation
        .light_bridge
        .entity_for_map_index(0)
        .unwrap();
    assert_eq!(
        ctx.registry.borrow().get_tags(light_id).unwrap(),
        &["combat_only"],
    );

    assert_eq!(app.presentation.fog_volume_bridge.entity_count(), 1);
    assert_eq!(app.presentation.fog_volume_bridge.cached_aabb_count(), 1);
    assert!(app.presentation.fog_volume_bridge.active_aabbs().is_empty());
    assert_eq!(app.collision_world.triangle_count(), 1);
    assert_eq!(app.collision_world.vertex_count(), 3);
}

// Telemetry: unload writes `unload` naming the level it unloads, its
// generation and `.prl` in the payload, then clears the running level, so
// events after it name none. Nothing is written without a running level.
#[test]
fn unload_writes_an_unload_event_naming_the_level_then_clears_it() {
    let (hub, _scope) = telemetry_hub();
    let mut app = test_app();
    let level =
        crate::startup::timing_events::committed_level(4, std::path::Path::new("maps/a.prl"));
    postretro_telemetry::set_level(Some(level.clone()));
    app.unload_level();
    assert_eq!(postretro_telemetry::level(), None);
    let events = lifecycle_events(&hub);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].kind, postretro_telemetry::Kind::Unload);
    assert_eq!(events[0].level.as_ref(), Some(&level));
    assert_eq!(payload_generation(&events[0]), Some(4));
    assert_eq!(events[0].payload["prl"].as_str(), Some(level.map.as_str()));
    assert!(std::path::Path::new(&level.map).is_absolute());
    app.unload_level();
    assert_eq!(lifecycle_events(&hub).len(), 1, "no level, no unload event");
}
