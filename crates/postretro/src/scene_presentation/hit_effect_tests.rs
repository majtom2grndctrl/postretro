// A hit on a declared surface: the layer it throws, what stops it, where it
// lands and which draw it reaches.
// See: context/lib/entity_model.md §8

use std::sync::Arc;

use postretro_entities::{DataRegistry, ScriptCtx};
use postretro_foundation::{
    DrawRange, ImpactBlock, ImpactDefaults, ParticleBlend, ParticleCollide, ParticleEffect,
    ParticleEffectRegistry, ParticleLayer, SurfaceDescriptor, SurfaceRegistry,
};
use postretro_render_cpu::smoke::SPRITE_INSTANCE_SIZE;
use postretro_stage_timing::TimingGate;
use postretro_visibility::VisibleCells;

use super::*;
use crate::collision::CollisionWorld;
use crate::collision::moving::MoverCollider;
use crate::collision::test_movers::{DoorPoses, door_slab};
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;
use crate::startup::surface_report::InstalledSurfaces;

#[path = "script_throw_tests.rs"]
mod script_throw_tests;

const CHIP: &str = "chip";
const BURST: usize = 8;
/// The sprite the engine's dust draws, and how many a throw of it holds.
const DUST: &str = "impact/dust";
const DUST_BURST: std::ops::RangeInclusive<usize> = 3..=5;

fn chips() -> ParticleEffect {
    ParticleEffect {
        name: "concrete_hit".to_owned(),
        layers: Arc::new([ParticleLayer {
            burst: [BURST as u32; 2],
            speed: DrawRange::new(2.0, 4.0),
            spread_degrees: 50.0,
            gravity_scale: DrawRange::fixed(1.0),
            size: Some(DrawRange::fixed(0.04)),
            collide: Some(ParticleCollide::Stick),
            ..ParticleLayer::new(ParticleBlend::Cutout, CHIP, DrawRange::fixed(4000.0))
        }]),
    }
}

fn concrete() -> SurfaceDescriptor {
    SurfaceDescriptor {
        name: "concrete".to_owned(),
        textures: vec!["concrete".to_owned()],
        impact: ImpactBlock::throwing("concrete_hit"),
    }
}

/// A mod whose concrete throws [`chips`].
fn chipping_concrete(data: &mut DataRegistry) {
    data.replace_particles(ParticleEffectRegistry::new(vec![chips()]));
    data.replace_surfaces(SurfaceRegistry::new(vec![concrete()]));
}

/// A wall at z = 0 facing +Z and wearing `wall`, and a plain floor at y = 0
/// before it.
fn corner(wall: &str) -> CollisionWorld {
    CollisionWorld::from_textured_triangles_for_test(
        [
            [-10.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [-10.0, 10.0, 0.0],
            [-10.0, 0.0, 10.0],
            [10.0, 0.0, 10.0],
        ]
        .map(Vec3::from)
        .to_vec(),
        vec![[0, 1, 2], [0, 2, 3], [0, 4, 5], [0, 5, 1]],
        vec![0, 0, 1, 1],
        vec![wall.to_owned(), "floor_plain".to_owned()],
    )
}

/// Shoot the wall once and present `frames` frames of a 60th of a second.
fn after_a_shot(wall: &str, frames: u32) -> PresentationState {
    after_a_shot_among(wall, frames, (&[], &DoorPoses::default()), |_| usize::MAX)
}

/// One frame of a shot at `wall` in the mod `declare` fills in.
fn first_frame_in(declare: impl Fn(&mut DataRegistry), wall: &str) -> PresentationState {
    let no_movers = (&[][..], &DoorPoses::default());
    after_a_shot_in(declare, wall, 1, no_movers, |_| usize::MAX)
}

/// [`after_a_shot`] among `movers` at their poses, with `casts(frame)` particle
/// casts allowed on each frame.
fn after_a_shot_among(
    wall: &str,
    frames: u32,
    (movers, poses): (&[MoverCollider], &DoorPoses),
    casts: impl Fn(u32) -> usize,
) -> PresentationState {
    after_a_shot_in(chipping_concrete, wall, frames, (movers, poses), casts)
}

fn after_a_shot_in(
    declare: impl Fn(&mut DataRegistry),
    wall: &str,
    frames: u32,
    (movers, poses): (&[MoverCollider], &DoorPoses),
    casts: impl Fn(u32) -> usize,
) -> PresentationState {
    let collision = corner(wall);
    let script_ctx = ScriptCtx::new();
    script_ctx.gravity.set(-9.81);
    declare(&mut script_ctx.data_registry.borrow_mut());
    let eye = Vec3::new(0.0, 1.5, 5.0);
    let shot = crate::collision::cast_ray(&collision, eye, Vec3::NEG_Z, 100.0)
        .expect("the shot meets the wall");
    crate::weapon::spawn_impact_effect_at(
        &mut script_ctx.registry.borrow_mut(),
        &postretro_entities::ImpactContact::new(
            eye + Vec3::NEG_Z * shot.time_of_impact,
            shot.normal,
            None,
        ),
        &crate::weapon::BurstSource::default(),
    );

    let mut state = PresentationState::new();
    state.particle_render.register_sprite(DUST);
    state.particle_render.register_sprite(CHIP);
    state.surfaces = InstalledSurfaces::of_textures(
        &[wall.to_owned(), "floor_plain".to_owned()],
        &script_ctx.data_registry.borrow(),
    );
    let world = PresentationWorld {
        script_ctx: &script_ctx,
        level: None,
        collision: &collision,
        movers,
        mesh_clip_tables: &MeshClipTables::new(),
        hit_zone_store: &HitZoneStore::new(),
        environment_volumes: &Default::default(),
        environment_fluids: &Default::default(),
        net_endpoint: None,
    };
    let cpu = PresentationCpu::new(TimingGate::OFF);
    for frame in 0..frames {
        let step = FrameStep {
            span: StepSpan::Whole,
            frame_dt: 1.0 / 60.0,
            alpha: 1.0,
            presentation_tick: 0.0,
            mover_poses: poses,
            collision_budget: CollisionBudget {
                casts: casts(frame),
                viewpoint: None,
            },
        };
        emit_particles(&mut state, world, step, &cpu);
        step_particles(&mut state, world, step, &cpu);
        assert!(state.particle_pool.casts() <= casts(frame), "frame {frame}");
    }
    state
}

#[test]
fn a_shot_at_concrete_throws_its_chips_and_they_land_on_the_floor() {
    let flying = after_a_shot("walls/concrete_03", 2);
    assert_eq!(flying.particle_pool.len(), BURST, "its layer alone");
    for chip in flying.particle_pool.iter() {
        assert_eq!(chip.blend, ParticleBlend::Cutout);
        assert!(
            chip.velocity.z > 0.5,
            "off the wall, at {} moving {}",
            chip.position,
            chip.velocity
        );
    }

    let landed = after_a_shot("walls/concrete_03", 150);
    assert_eq!(landed.particle_pool.len(), BURST);
    for chip in landed.particle_pool.iter() {
        assert!(
            (0.0..0.05).contains(&chip.position.y) && chip.position.z > 0.0,
            "at rest on the floor, before the wall: {}",
            chip.position
        );
    }
}

/// A door stands before the wall the shot strikes. The step meets it where the
/// host draws it, so chips pass where it stood once it has slid away.
#[test]
fn chips_end_on_a_door_where_the_host_draws_it() {
    let door = [door_slab(7, 10.0, 10.0, 0.05)];
    let chips_left = |along: f32| {
        let poses = DoorPoses::default().place(7, Vec3::new(along, 0.0, 0.3), glam::Quat::IDENTITY);
        after_a_shot_among("concrete", 60, (&door, &poses), |_| usize::MAX)
            .particle_pool
            .len()
    };
    assert_eq!(chips_left(0.0), 0, "shut");
    assert_eq!(chips_left(30.0), BURST, "slid away");
}

/// The tier changes under chips already in the air, with nothing reloaded.
#[test]
fn a_lower_cast_limit_takes_hold_on_the_chips_already_flying() {
    let below_the_floor = |casts: fn(u32) -> usize| {
        let state = after_a_shot_among("concrete", 150, (&[], &DoorPoses::default()), casts);
        let chips = state.particle_pool.iter();
        chips.filter(|chip| chip.position.y < -1.0).count()
    };
    assert_eq!(below_the_floor(|_| BURST), 0, "a cast each lands them all");
    assert_eq!(
        below_the_floor(|frame| if frame < 4 { BURST } else { 0 }),
        BURST,
        "none may ask again, so each falls through the floor"
    );
}

/// Read each frame, so the player's change needs no reload.
#[test]
fn the_windowed_frame_takes_its_cast_limit_from_the_players_tier() {
    let host: String = include_str!("../frame_loop/render_prep.rs")
        .split_whitespace()
        .collect();
    assert!(
        host.contains("casts:particle_collision_casts(session.player_options.particle_quality)")
    );
}

fn assert_dust(state: &PresentationState) {
    assert!(DUST_BURST.contains(&state.particle_pool.len()));
    let mut thrown = state.particle_pool.iter();
    assert!(thrown.all(|speck| speck.blend == ParticleBlend::Additive));
}

/// The mod's own surface default stands in for it where it has one.
#[test]
fn a_shot_at_an_undeclared_wall_throws_the_engines_dust() {
    assert_dust(&first_frame_in(|_| {}, "tile_panel"));

    let chipping = first_frame_in(
        |data| {
            data.replace_particles(ParticleEffectRegistry::new(vec![chips()]));
            data.impact_defaults = ImpactDefaults {
                surface: Some(ImpactBlock::throwing("concrete_hit")),
                ..Default::default()
            };
        },
        "tile_panel",
    );
    assert_eq!(chipping.particle_pool.len(), BURST);
}

/// A malformed surface goes and its texture throws as if never declared, while
/// the others stand.
#[test]
fn a_dropped_surfaces_wall_throws_as_if_undeclared() {
    let declare = |data: &mut DataRegistry| {
        chipping_concrete(data);
        let broken = SurfaceDescriptor {
            name: "tile".to_owned(),
            textures: vec!["tile".to_owned(), String::new()],
            ..concrete()
        };
        data.replace_surfaces(SurfaceRegistry::from_declarations(
            "manifest",
            [Ok(broken), Ok(concrete())],
        ));
    };
    assert_dust(&first_frame_in(declare, "tile_panel"));
    let concrete_wall = first_frame_in(declare, "concrete_03");
    assert_eq!(concrete_wall.particle_pool.len(), BURST);
}

#[test]
fn thrown_chips_reach_the_cutout_draw_and_dust_the_additive_one() {
    for (wall, blend, sprites) in [
        ("concrete", ParticleBlend::Cutout, BURST..=BURST),
        ("tile", ParticleBlend::Additive, DUST_BURST),
    ] {
        let mut state = after_a_shot(wall, 1);
        state.particle_render.collect(
            &ScriptCtx::new().registry.borrow(),
            &state.particle_pool,
            None,
            &VisibleCells::DrawAll,
        );
        let draws: Vec<_> = state.particle_render.sprite_draws().collect();
        let [draw] = draws.as_slice() else {
            panic!("{wall}: {} draws", draws.len());
        };
        assert_eq!(draw.blend, blend, "{wall}");
        let drawn = draw.instances.len() / SPRITE_INSTANCE_SIZE;
        assert!(sprites.contains(&drawn), "{wall}: {drawn}");
    }
}
