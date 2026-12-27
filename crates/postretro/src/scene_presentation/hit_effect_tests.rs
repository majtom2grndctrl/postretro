// A hit on a declared surface: the layer it throws, where it lands and which
// draw it reaches.
// See: context/lib/entity_model.md §8

use std::sync::Arc;

use postretro_entities::ScriptCtx;
use postretro_foundation::{
    DrawRange, ParticleBlend, ParticleCollide, ParticleEffect, ParticleEffectRegistry,
    ParticleLayer, SurfaceDescriptor, SurfaceRegistry,
};
use postretro_render_cpu::smoke::SPRITE_INSTANCE_SIZE;
use postretro_stage_timing::TimingGate;
use postretro_visibility::VisibleCells;

use super::*;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;

const CHIP: &str = "chip";
const BURST: usize = 8;

fn chips() -> ParticleEffect {
    ParticleEffect {
        name: "concrete_hit".to_owned(),
        layers: Arc::new([ParticleLayer {
            blend: ParticleBlend::Cutout,
            sprite: CHIP.to_owned(),
            burst: [BURST as u32; 2],
            lifetime_ms: DrawRange::fixed(4000.0),
            speed: DrawRange::new(2.0, 4.0),
            spread_degrees: 50.0,
            gravity_scale: DrawRange::fixed(1.0),
            drag: DrawRange::ZERO,
            size: DrawRange::fixed(0.04),
            collide: Some(ParticleCollide::Stick),
        }]),
    }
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
    let collision = corner(wall);
    let script_ctx = ScriptCtx::new();
    script_ctx.gravity.set(-9.81);
    {
        let mut data = script_ctx.data_registry.borrow_mut();
        data.replace_particles(ParticleEffectRegistry::new(vec![chips()]));
        data.replace_surfaces(SurfaceRegistry::new(vec![SurfaceDescriptor {
            name: "concrete".to_owned(),
            textures: vec!["concrete".to_owned()],
            particles: Some("concrete_hit".to_owned()),
        }]));
    }
    let eye = Vec3::new(0.0, 1.5, 5.0);
    let shot = crate::collision::cast_ray(&collision, eye, Vec3::NEG_Z, 100.0)
        .expect("the shot meets the wall");
    crate::weapon::spawn_impact_effect_at(
        &mut script_ctx.registry.borrow_mut(),
        eye + Vec3::NEG_Z * shot.time_of_impact,
        shot.normal,
    );

    let mut state = PresentationState::new();
    state
        .particle_render
        .register_sprite(crate::weapon::impact_collection_id());
    state.particle_render.register_sprite(CHIP);
    let world = PresentationWorld {
        script_ctx: &script_ctx,
        level: None,
        collision: &collision,
        mesh_clip_tables: &MeshClipTables::new(),
        hit_zone_store: &HitZoneStore::new(),
        environment_volumes: &Default::default(),
        environment_fluids: &Default::default(),
        net_endpoint: None,
    };
    let cpu = PresentationCpu::new(TimingGate::OFF);
    let step = FrameStep {
        frame_dt: 1.0 / 60.0,
        script_delta: 1.0 / 60.0,
        alpha: 1.0,
        presentation_tick: 0.0,
    };
    for _ in 0..frames {
        emit_particles(&mut state, world, step, &cpu);
        step_particles(&mut state, world, step.frame_dt, &cpu);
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

#[test]
fn a_shot_at_an_undeclared_wall_throws_the_engines_burst() {
    let state = after_a_shot("metal_panel", 1);
    assert_eq!(
        state.particle_pool.len(),
        crate::weapon::IMPACT_PARTICLE_COUNT
    );
    assert!(
        state
            .particle_pool
            .iter()
            .all(|spark| spark.blend == ParticleBlend::Additive)
    );
}

#[test]
fn thrown_chips_reach_the_cutout_draw_and_the_burst_the_additive_one() {
    let burst = crate::weapon::IMPACT_PARTICLE_COUNT;
    for (wall, blend, sprites) in [
        ("concrete", ParticleBlend::Cutout, BURST),
        ("metal", ParticleBlend::Additive, burst),
    ] {
        let mut state = after_a_shot(wall, 1);
        state.particle_render.collect(
            &ScriptCtx::new().registry.borrow(),
            &state.particle_pool,
            None,
            &VisibleCells::DrawAll,
        );
        let draws: Vec<_> = state
            .particle_render
            .sprite_draws()
            .map(|draw| (draw.blend, draw.instances.len() / SPRITE_INSTANCE_SIZE))
            .collect();
        assert_eq!(draws, [(blend, sprites)], "{wall}");
    }
}
