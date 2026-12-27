// Billboard ghost collection: mapped-cell culling, the packed look and pose, fading
// after despawn, which bodies are billboards at all, and the sprite's own opacity
// through the flash limiter.
// See: context/lib/rendering_pipeline.md §7.9, §7.4, §7.8 · context/lib/entity_model.md §7d

use std::collections::BTreeSet;

use glam::{Quat, Vec3};
use postretro_entities::components::light::{FalloffKind, LightComponent, LightKind};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::sprite_visual::SpriteVisual;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::SeamlessMapping;
use postretro_level_loader::{CellData, CellLocatorChild, CellLocatorNodeData, LevelWorld};
use postretro_render_cpu::flash_clamp::INTENSITY_RATE_PER_SECOND;
use postretro_render_cpu::flash_limiter::{LimiterFrameInput, pack_limiter_frame};
use postretro_render_cpu::ghost_instance::{GHOST_SPRITE_INSTANCE_SIZE, GhostInstanceLook};
use postretro_sim::particle_pool::ParticlePool;
use postretro_visibility::VisibleCells;

use super::*;
use crate::ghost_links::{GhostCategory, GhostLook};
use crate::scripting_systems::light_bridge::LightBridge;

const REAL_CELL: u32 = 0;
const MAPPED_CELL: u32 = 1;
const SOURCE: Vec3 = Vec3::new(12.0, 1.0, 2.0);
const COLLECTION: &str = "rocket_trail";
const STYLE: GhostLook = GhostLook {
    tint: [0.6, 0.8, 1.0],
    opacity: 0.5,
    saturation: 0.25,
};

fn cell(min: Vec3, max: Vec3) -> CellData {
    CellData {
        bounds_min: min,
        bounds_max: max,
        face_start: 0,
        face_count: 0,
        portal_ref_start: 0,
        portal_ref_count: 0,
        is_solid: false,
        is_exterior: false,
        is_drawable: false,
    }
}

/// Cell 0 holds the real copy (x >= 0), cell 1 the other copy (x < 0).
fn two_copy_world() -> LevelWorld {
    LevelWorld::new_visibility_only(
        vec![
            cell(Vec3::new(0.0, -100.0, -100.0), Vec3::splat(100.0)),
            cell(Vec3::splat(-100.0), Vec3::new(0.0, 100.0, 100.0)),
        ],
        Vec::new(),
        CellLocatorChild::Node(0),
        vec![CellLocatorNodeData {
            plane_normal: Vec3::X,
            plane_distance: 0.0,
            front: CellLocatorChild::Cell(REAL_CELL as usize),
            back: CellLocatorChild::Cell(MAPPED_CELL as usize),
        }],
        Vec::new(),
        false,
    )
    .unwrap()
}

fn mapping() -> SeamlessMapping {
    SeamlessMapping::new(
        Vec3::new(10.0, 0.0, 0.0),
        0.0,
        Vec3::new(-20.0, 0.0, 0.0),
        std::f32::consts::FRAC_PI_2,
    )
}

fn sprite() -> SpriteVisual {
    SpriteVisual {
        collection: COLLECTION.into(),
        size: 0.75,
        opacity: 0.8,
        rotation: 0.3,
        tint: [1.0; 3],
    }
}

/// A projectile display copy with a sprite body: presentation provenance and
/// no gameplay state, as a client's remote shot or the host's remote-fire flight.
fn spawn_projectile_copy(registry: &mut EntityRegistry, at: Vec3) -> EntityId {
    let id = registry.spawn(Transform {
        position: at,
        ..Default::default()
    });
    registry.set_component(id, sprite()).unwrap();
    registry
        .set_component(
            id,
            DescriptorProvenance {
                canonical_name: "rocket_launcher".into(),
                owned_components: BTreeSet::new(),
                map_overrides: BTreeSet::new(),
                spawn_path: DescriptorSpawnPath::ProjectilePresentation,
            },
        )
        .unwrap();
    id
}

fn member(entity: EntityId, membership: f32, frozen: bool) -> GhostMember {
    let mapping = mapping();
    let source = Transform {
        position: SOURCE,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    GhostMember {
        link: 0,
        entity,
        category: GhostCategory::Projectiles,
        membership,
        frozen,
        mapping,
        source,
        mapped: Transform {
            position: mapping.point(source.position),
            rotation: mapping.rotation() * source.rotation,
            scale: source.scale,
        },
        look: STYLE,
    }
}

/// One decoded ghost sprite: position, frame, size, rotation, look.
#[derive(Debug, PartialEq)]
struct Decoded {
    position: Vec3,
    frame: u32,
    size: f32,
    rotation: f32,
    look: GhostInstanceLook,
}

fn decode(bytes: &[u8]) -> Vec<Decoded> {
    let (instances, rest) = bytes.as_chunks::<GHOST_SPRITE_INSTANCE_SIZE>();
    assert!(rest.is_empty(), "whole instances only");
    instances
        .iter()
        .map(|instance| {
            let word =
                |i: usize| u32::from_ne_bytes(instance[i * 4..i * 4 + 4].try_into().unwrap());
            let float = |i: usize| f32::from_bits(word(i));
            Decoded {
                position: Vec3::new(float(0), float(1), float(2)),
                frame: word(3),
                size: float(4),
                rotation: float(5),
                look: GhostInstanceLook::unpack([word(6), word(7)]),
            }
        })
        .collect()
}

struct Fixture {
    world: LevelWorld,
    particles: ParticleRenderCollector,
    ghosts: BillboardGhostRenderCollector,
}

impl Fixture {
    fn new() -> Self {
        let mut particles = ParticleRenderCollector::new();
        particles.register_sprite(COLLECTION);
        Self {
            world: two_copy_world(),
            particles,
            ghosts: BillboardGhostRenderCollector::default(),
        }
    }

    fn collect(
        &mut self,
        registry: &EntityRegistry,
        members: &[GhostMember],
        visible: &VisibleCells,
    ) {
        self.collect_limited(registry, members, visible, None);
    }

    fn collect_limited(
        &mut self,
        registry: &EntityRegistry,
        members: &[GhostMember],
        visible: &VisibleCells,
        limiter: Option<LimiterFrameUniform>,
    ) {
        self.ghosts.judge(
            registry,
            members,
            &mut self.particles,
            &BillboardGhostJudgeFrame {
                presentation_tick: 0.0,
                limiter,
            },
        );
        self.view(visible);
        self.ghosts.finish_presentation(true);
    }

    fn view(&mut self, visible: &VisibleCells) {
        self.ghosts.collect(&BillboardGhostView {
            world: &self.world,
            visible,
        });
    }

    fn drawn(&self) -> Vec<Decoded> {
        let collections: Vec<_> = self.ghosts.iter_collections(&self.particles).collect();
        assert!(collections.iter().all(|(name, _)| *name == COLLECTION));
        collections
            .into_iter()
            .flat_map(|(_, bytes)| decode(bytes))
            .collect()
    }
}

// Billboards: a projectile billboard ghost draws when its
// mapped cell is visible and not otherwise, with the real cell visible and not.
#[test]
fn billboard_ghost_draws_when_its_mapped_cell_is_visible_whatever_the_real_cell() {
    let mut registry = EntityRegistry::new();
    let shot = spawn_projectile_copy(&mut registry, SOURCE);
    let members = [member(shot, 1.0, false)];
    let mut fixture = Fixture::new();
    assert_eq!(
        fixture.world.locate_cell(members[0].mapped.position) as u32,
        MAPPED_CELL
    );
    for (visible, draws) in [
        (vec![REAL_CELL, MAPPED_CELL], true),
        (vec![MAPPED_CELL], true),
        (vec![REAL_CELL], false),
        (vec![], false),
    ] {
        fixture.collect(&registry, &members, &VisibleCells::Culled(visible.clone()));
        assert_eq!(fixture.drawn().len(), usize::from(draws), "{visible:?}");
    }
}

// The ghost sprite sits at the mapped position with the body's size, rotation
// and frame, its presented opacity the link's opacity times membership times the
// sprite's own, and the link's tint and saturation.
#[test]
fn billboard_ghost_packs_the_mapped_position_and_the_presented_look() {
    let mut registry = EntityRegistry::new();
    let shot = spawn_projectile_copy(&mut registry, SOURCE);
    let ghost = member(shot, 0.5, false);
    let mut fixture = Fixture::new();
    fixture.collect(&registry, &[ghost], &VisibleCells::DrawAll);
    let drawn = fixture.drawn();
    assert_eq!(drawn.len(), 1);
    let drawn = &drawn[0];
    assert!(drawn.position.abs_diff_eq(ghost.mapped.position, 1e-5));
    assert_eq!((drawn.size, drawn.rotation, drawn.frame), (0.75, 0.3, 0));
    let opacity = STYLE.opacity * 0.5 * sprite().opacity;
    assert!(
        (drawn.look.opacity - opacity).abs() < 1e-4,
        "{:?}",
        drawn.look
    );
    assert!((drawn.look.saturation - STYLE.saturation).abs() < 1e-4);
    for channel in 0..3 {
        assert!((drawn.look.tint[channel] - STYLE.tint[channel]).abs() < 0.5 / 255.0 + 1e-6);
    }
}

// A fading billboard ghost redraws its last sprite at its last in-volume
// mapped position after its projectile despawns.
#[test]
fn a_fading_billboard_ghost_redraws_its_cached_sprite_after_despawn() {
    let mut registry = EntityRegistry::new();
    let shot = spawn_projectile_copy(&mut registry, SOURCE);
    let mut fixture = Fixture::new();
    fixture.collect(
        &registry,
        &[member(shot, 1.0, false)],
        &VisibleCells::DrawAll,
    );
    registry.despawn(shot).unwrap();

    let fading = member(shot, 0.4, true);
    fixture.collect(&registry, &[fading], &VisibleCells::DrawAll);
    let drawn = fixture.drawn();
    assert_eq!(drawn.len(), 1);
    assert!(drawn[0].position.abs_diff_eq(fading.mapped.position, 1e-5));

    // Faded out: no member, no sprite, and nothing left to redraw.
    fixture.collect(&registry, &[], &VisibleCells::DrawAll);
    assert!(fixture.drawn().is_empty());
    fixture.collect(&registry, &[fading], &VisibleCells::DrawAll);
    assert!(fixture.drawn().is_empty(), "a dropped sprite never returns");
}

// Judged once, a billboard ghost packs one look for every view, its clamp steps
// by presented time alone, and a frame no view saw it on still caches its sprite.
#[test]
fn a_billboard_ghost_look_steps_once_a_judged_frame_whatever_draws_it() {
    let mut registry = EntityRegistry::new();
    let shot = spawn_projectile_copy(&mut registry, SOURCE);
    let ghost = |membership: f32, frozen: bool| GhostMember {
        look: GhostLook {
            opacity: 1.0,
            ..STYLE
        },
        ..member(shot, membership, frozen)
    };
    let limit = |elapsed_seconds: f32| {
        Some(pack_limiter_frame(
            LimiterFrameInput { elapsed_seconds },
            true,
            false,
        ))
    };
    let unseen = VisibleCells::Culled(Vec::new());
    let dt = 1.0 / 60.0;
    let cap = INTENSITY_RATE_PER_SECOND * dt;
    let start = 0.5 * sprite().opacity;

    let mut fixture = Fixture::new();
    fixture.collect_limited(&registry, &[ghost(0.5, false)], &unseen, limit(dt));
    assert!(fixture.drawn().is_empty(), "culled");
    registry.despawn(shot).unwrap();
    // A small rise the rate cap alone holds, over one frame, on the sprite
    // cached while no view saw it.
    let asked = 0.5 + 1.4 * cap / sprite().opacity;
    fixture.collect_limited(&registry, &[ghost(asked, true)], &unseen, limit(dt));
    for _ in 0..3 {
        fixture.view(&VisibleCells::DrawAll);
        let drawn = fixture.drawn();
        assert_eq!(drawn.len(), 1, "packed once a view");
        assert_eq!((drawn[0].size, drawn[0].rotation), (0.75, 0.3));
        assert!((drawn[0].look.opacity - (start + cap)).abs() < 1e-4);
    }
    fixture.collect_limited(
        &registry,
        &[ghost(asked, true)],
        &VisibleCells::DrawAll,
        limit(0.0),
    );
    let held = fixture.drawn()[0].look.opacity;
    assert!((held - (start + cap)).abs() < 1e-4, "no time, no step");
}

// Only projectile billboard bodies ghost here: a bare sprite entity is never a
// billboard body, and a model-bodied projectile draws through the skinned ghost
// collector instead.
#[test]
fn bare_sprites_and_model_bodied_projectiles_draw_no_billboard_ghost() {
    let mut registry = EntityRegistry::new();
    let bare = registry.spawn(Transform::default());
    registry.set_component(bare, sprite()).unwrap();
    let model = spawn_projectile_copy(&mut registry, SOURCE);
    registry.remove_component::<SpriteVisual>(model).unwrap();
    registry
        .set_component(model, MeshComponent::stateless("models/rocket.glb".into()))
        .unwrap();
    let mut fixture = Fixture::new();
    fixture.collect(
        &registry,
        &[member(bare, 1.0, false), member(model, 1.0, false)],
        &VisibleCells::DrawAll,
    );
    assert!(fixture.drawn().is_empty());
}

// Regression: billboard ghosts tested membership and drew at the interpolated
// pose, up to a tick behind the uninterpolated billboard the real pass draws.
#[test]
fn a_billboard_body_presents_at_its_current_transform_and_other_members_interpolate() {
    let mut registry = EntityRegistry::new();
    let previous = Vec3::new(10.0, 1.0, 2.0);
    let shot = spawn_projectile_copy(&mut registry, previous);
    let pawn = registry.spawn(Transform {
        position: previous,
        ..Default::default()
    });
    registry
        .set_component(pawn, MeshComponent::stateless("models/pawn.glb".into()))
        .unwrap();
    // A tick moves both; neither has been snapshotted since spawn.
    for id in [shot, pawn] {
        registry
            .set_component(
                id,
                Transform {
                    position: SOURCE,
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let alpha = 0.5;
    let billboard = ghost_presented_transform(&registry, shot, alpha).unwrap();
    assert!(billboard.position.abs_diff_eq(SOURCE, 1e-6));
    let mesh = ghost_presented_transform(&registry, pawn, alpha).unwrap();
    assert!(
        mesh.position
            .abs_diff_eq(previous.lerp(SOURCE, alpha), 1e-5)
    );
}

// Play above the tick rate draws frames between two ticks with no copy of the
// world to move, and there a sprite projectile holds its tick pose as one.
#[test]
fn a_sprite_projectile_its_light_and_its_ghost_hold_the_tick_pose_at_any_alpha() {
    let mut registry = EntityRegistry::new();
    let shot = spawn_projectile_copy(&mut registry, Vec3::new(10.0, 1.0, 2.0));
    registry
        .set_component(
            shot,
            LightComponent {
                origin: [0.0; 3],
                light_type: LightKind::Point,
                intensity: 1.0,
                color: [1.0; 3],
                falloff_model: FalloffKind::InverseSquared,
                falloff_range: 4.0,
                cone_angle_inner: None,
                cone_angle_outer: None,
                cone_direction: None,
                is_dynamic: true,
                animated_slot: None,
                follow_transform: true,
                carrier: None,
                animation: None,
                follow_glow: false,
            },
        )
        .unwrap();
    registry.snapshot_transforms();
    let tick_pose = Transform {
        position: SOURCE,
        ..Default::default()
    };
    registry.set_component(shot, tick_pose).unwrap();

    let packed_position = |bytes: &[u8]| {
        Vec3::from_array(
            [0, 4, 8].map(|at| f32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap())),
        )
    };
    for alpha in [0.25, 0.5, 0.75] {
        let blended = registry.interpolated_transform(shot, alpha).unwrap();
        assert_ne!(blended.position, SOURCE, "the alpha must matter");

        let mut sprites = ParticleRenderCollector::new();
        sprites.register_sprite(COLLECTION);
        sprites.collect(
            &registry,
            &ParticlePool::new(),
            None,
            &VisibleCells::DrawAll,
        );
        let (_, body) = sprites.iter_collections().next().unwrap();
        assert_eq!(packed_position(body), SOURCE);

        let mut lights = LightBridge::new();
        lights.populate_from_level(&[], &mut registry, 0);
        let light = lights.update(&mut registry, 0.0, alpha).unwrap();
        assert_eq!(packed_position(light.lights_bytes), SOURCE);

        let ghosted = ghost_presented_transform(&registry, shot, alpha).unwrap();
        assert_eq!(ghosted.position, SOURCE);
    }
}

// AC 16 (coop--remote-presentation-timeline): an undrawn member has no
// presented pose, so it never enters ghost membership; drawn, each keeps its
// pose (the billboard raw, the mesh blended).
#[test]
fn ghost_presented_transform_is_none_for_undrawn_entity_and_keeps_each_pose_when_drawn() {
    let mut registry = EntityRegistry::new();
    let previous = Vec3::new(10.0, 1.0, 2.0);
    let shot = spawn_projectile_copy(&mut registry, previous);
    let pawn = registry.spawn(Transform {
        position: previous,
        ..Default::default()
    });
    registry
        .set_component(pawn, MeshComponent::stateless("models/pawn.glb".into()))
        .unwrap();
    for id in [shot, pawn] {
        registry
            .set_component(
                id,
                Transform {
                    position: SOURCE,
                    ..Default::default()
                },
            )
            .unwrap();
        registry.set_drawn(id, false).unwrap();
    }
    let alpha = 0.5;
    assert!(ghost_presented_transform(&registry, shot, alpha).is_none());
    assert!(ghost_presented_transform(&registry, pawn, alpha).is_none());

    for id in [shot, pawn] {
        registry.set_drawn(id, true).unwrap();
    }
    let billboard = ghost_presented_transform(&registry, shot, alpha).unwrap();
    assert!(billboard.position.abs_diff_eq(SOURCE, 1e-6));
    let mesh = ghost_presented_transform(&registry, pawn, alpha).unwrap();
    assert!(
        mesh.position
            .abs_diff_eq(previous.lerp(SOURCE, alpha), 1e-5)
    );
}

// AC 17d (coop--remote-presentation-timeline, research O55): a ghost's pose
// carries the emergence offset, current for a billboard body and blended by
// alpha for a mesh body.
#[test]
fn ghost_presented_transform_carries_the_emergence_offset() {
    let mut registry = EntityRegistry::new();
    let previous = Vec3::new(10.0, 1.0, 2.0);
    let shot = spawn_projectile_copy(&mut registry, previous);
    let pawn = registry.spawn(Transform {
        position: previous,
        ..Default::default()
    });
    registry
        .set_component(pawn, MeshComponent::stateless("models/pawn.glb".into()))
        .unwrap();
    let (offset_previous, offset_current) = (Vec3::new(-2.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
    for id in [shot, pawn] {
        registry
            .set_component(
                id,
                Transform {
                    position: SOURCE,
                    ..Default::default()
                },
            )
            .unwrap();
        registry
            .set_emergence_offset(id, Some(offset_previous), offset_current)
            .unwrap();
    }
    let alpha = 0.5;
    let billboard = ghost_presented_transform(&registry, shot, alpha).unwrap();
    assert!(
        billboard
            .position
            .abs_diff_eq(SOURCE + offset_current, 1e-6)
    );
    let mesh = ghost_presented_transform(&registry, pawn, alpha).unwrap();
    let blended = previous.lerp(SOURCE, alpha) + offset_previous.lerp(offset_current, alpha);
    assert!(mesh.position.abs_diff_eq(blended, 1e-5));
}

fn limiter(dt: f32, enabled: bool) -> LimiterFrameUniform {
    pack_limiter_frame(
        LimiterFrameInput {
            elapsed_seconds: dt,
        },
        enabled,
        false,
    )
}

/// A steady, opaque, white link look: the ghost's own look never changes, so
/// what the drawn opacity does comes from the sprite alone.
fn steady(entity: EntityId) -> GhostMember {
    GhostMember {
        look: GhostLook {
            tint: [1.0; 3],
            opacity: 1.0,
            saturation: 1.0,
        },
        ..member(entity, 1.0, false)
    }
}

/// Present `sprite_opacity(n)` as the shot's own sprite opacity for `frames`
/// frames at 60 Hz under a steady look; return each frame's asked and drawn
/// opacity (0 when no sprite packs).
fn present_sprite_opacity(
    limiter_on: Option<bool>,
    frames: usize,
    sprite_opacity: impl Fn(usize) -> f32,
) -> Vec<(f32, f32)> {
    let mut registry = EntityRegistry::new();
    let shot = spawn_projectile_copy(&mut registry, SOURCE);
    let members = [steady(shot)];
    let dt = 1.0 / 60.0;
    let mut fixture = Fixture::new();
    (0..frames)
        .map(|n| {
            let opacity = sprite_opacity(n);
            registry
                .set_component(
                    shot,
                    SpriteVisual {
                        opacity,
                        ..sprite()
                    },
                )
                .unwrap();
            fixture.collect_limited(
                &registry,
                &members,
                &VisibleCells::DrawAll,
                limiter_on.map(|enabled| limiter(dt, enabled)),
            );
            let drawn = fixture.drawn();
            assert!(drawn.len() <= 1);
            for ghost in &drawn {
                let look = ghost.look;
                assert!((look.saturation - 1.0).abs() < 1e-4, "steady: {look:?}");
                assert!(
                    look.tint.iter().all(|&channel| channel > 1.0 - 1.5 / 255.0),
                    "steady: {look:?}"
                );
            }
            (
                opacity,
                drawn.first().map_or(0.0, |ghost| ghost.look.opacity),
            )
        })
        .collect()
}

/// Counted transitions in the worst one-second window, WCAG-style from the
/// last extremum: the judge `render-cpu`'s clamp tests use, restated for a
/// series that reaches the screen through the billboard ghost collector.
fn worst_transitions(series: &[f32], dt: f32) -> usize {
    let mut times = Vec::new();
    let (mut ext, mut peak, mut dir, mut counted) = (series[0], series[0], 0.0f32, false);
    for (n, &v) in series.iter().enumerate().skip(1) {
        let beyond = (v - peak) * dir;
        if dir == 0.0 {
            if v != peak {
                dir = (v - peak).signum();
                peak = v;
            }
        } else if beyond > 0.0 {
            peak = v;
        } else if -beyond >= 0.1 {
            ext = peak;
            peak = v;
            dir = -dir;
            counted = false;
        }
        if !counted && (v - ext).abs() >= 0.1 && v.min(ext) < 0.8 {
            counted = true;
            times.push(n as f32 * dt);
        }
    }
    (0..times.len())
        .map(|i| {
            times[i..]
                .iter()
                .take_while(|&&t| t < times[i] + 1.0)
                .count()
        })
        .max()
        .unwrap_or(0)
}

// Regression: the sprite's own opacity multiplied in after the limiter, so a
// script strobing it drew unlimited. Strobing at 10 Hz under a steady look, it
// draws at most 3 flashes (6 transitions) in any second; with the limiter off
// by the player, or in a capture, it draws as asked and exceeds the budget.
#[test]
fn a_sprite_opacity_strobe_under_a_steady_ghost_look_is_limited() {
    let dt = 1.0 / 60.0;
    let strobe = |n: usize| -> f32 {
        if (n as f32 * dt * 10.0).fract() >= 0.5 {
            1.0
        } else {
            0.0
        }
    };
    let limited = present_sprite_opacity(Some(true), 120, strobe);
    let drawn: Vec<f32> = limited.iter().map(|&(_, drawn)| drawn).collect();
    assert!(worst_transitions(&drawn, dt) <= 6, "{drawn:?}");

    for unlimited in [
        present_sprite_opacity(Some(false), 120, strobe),
        present_sprite_opacity(None, 120, strobe),
    ] {
        for &(asked, drawn) in &unlimited {
            assert!((drawn - asked).abs() < 1e-4, "{asked} drew {drawn}");
        }
        let drawn: Vec<f32> = unlimited.iter().map(|&(_, drawn)| drawn).collect();
        assert!(worst_transitions(&drawn, dt) > 6);
    }
}

// An ordinary sprite fade-out under the limiter, slower than the rate cap
// and with the flash budget unspent, is never held: it draws as asked on
// every frame.
#[test]
fn a_sprite_opacity_fade_out_draws_unheld_under_the_limiter() {
    // Steady for a quarter second, then a half-second linear fade to nothing.
    let fade = |n: usize| -> f32 { (1.0 - n.saturating_sub(15) as f32 / 30.0).max(0.0) };
    for &(asked, drawn) in &present_sprite_opacity(Some(true), 60, fade) {
        assert!((drawn - asked).abs() < 1e-4, "{asked} drew {drawn}");
    }
}

// A sprite fade-out still presents once a strobe has spent the flash
// budget. The strobe runs until the limiter holds one of its rises, and the
// fade starts the next frame. From there the drawn opacity falls toward
// every lower ask at least at the rate cap, the exempt fall, and reaches
// nothing within a quarter second of the ask doing so.
#[test]
fn a_sprite_opacity_fade_out_presents_after_a_strobe_spends_the_budget() {
    let dt = 1.0 / 60.0;
    let cap = INTENSITY_RATE_PER_SECOND * dt;
    // 6 Hz between 0.9 and 0.6: each swing completes under the rate cap, so
    // it asks twelve transitions a second against a budget of six.
    let strobe = |n: usize| -> f32 { if (n / 5).is_multiple_of(2) { 0.9 } else { 0.6 } };
    let strobed = present_sprite_opacity(Some(true), 120, strobe);
    // A held rise: the rate cap alone would move it up by `cap`.
    let held = (1..strobed.len())
        .find(|&n| {
            let ((asked, drawn), before) = (strobed[n], strobed[n - 1].1);
            asked > before + 0.05 && drawn <= before + 1e-4
        })
        .expect("the strobe spends the flash budget, so the limiter holds a rise");
    assert!(strobed[held].1 > 0.5, "held at {:?}", strobed[held]);

    // From the strobe's top to nothing in a tenth of a second.
    let fade_frames = 6;
    let fade = |n: usize| -> f32 {
        if n <= held {
            strobe(n)
        } else {
            0.9 * (1.0 - (n - held) as f32 / fade_frames as f32).max(0.0)
        }
    };
    let asked_nothing = held + fade_frames;
    let quarter_second = 15;
    let frames = asked_nothing + quarter_second + 5;
    let faded = present_sprite_opacity(Some(true), frames, fade);
    assert_eq!(faded[..=held], strobed[..=held], "the same history");
    for n in held + 1..frames {
        let ((asked, drawn), before) = (faded[n], faded[n - 1].1);
        if asked < before {
            assert!(
                drawn <= asked.max(before - cap) + 1e-3,
                "frame {n}: asked {asked}, drew {drawn} after {before}"
            );
        }
    }
    for &(_, drawn) in &faded[asked_nothing + quarter_second..] {
        assert!(drawn < 1e-4, "{faded:?}");
    }
}
