// GPU proofs for the ghosts of see-through movers, under both `render.ghosts`
// modes: a gate's ghost keeps its holes, a glass door's covers what an opaque
// door's would, and neither changes another mover's ghost.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.9

use glam::{Mat4, Vec2, Vec3};
use postretro_level_format::surface_class::TextureSurface;
use postretro_render_cpu::ghost_transparency::GhostTransparency;

use super::Renderer;
use super::cutout_frame_test::{BACKDROP, FLAT, RELIEF, backdrop, fence, head_on};
use super::cutout_frame_test_fixtures::{
    CUTOUT, SceneTexels, TRANSLUCENT, Worn, colour_gap, dump_scene, install, pixel_at, plain,
    scene_texels, upright,
};
use super::fluid_reflection_frame_test_fixtures::FRAME;
use super::glossy_overlay_gate_frame_fixtures::{MOVER, set_mover};
use super::glossy_overlay_room_frame_test_fixtures::RoomMaterial;
use super::see_through_frame_test::{FADE, STRIPS, glass_renderer};
use super::see_through_mover_frame_test_fixtures::{
    door_of, install_door, install_movers, posed_texel, set_ghosts,
};

/// Where the ghosts stand: a link maps a mover, so its ghost is off its dock.
fn pose() -> Mat4 {
    Mat4::from_translation(Vec3::new(-0.4, 0.3, 0.0))
}

/// The wall, and a mover before it wearing `material` as `surface`, not drawn.
fn install_ghosted(renderer: &mut Renderer, material: RoomMaterial, surface: TextureSurface) {
    let worn = [
        BACKDROP,
        Worn {
            material,
            surface,
            ..BACKDROP
        },
    ];
    install(renderer, &[backdrop(0)], &worn, None, &[]);
    install_door(renderer, &[fence(1)]);
    set_mover(renderer, None);
}

/// Whether any level of this renderer has built the cutout ghosts' pipelines.
fn cutout_ghosts_built(renderer: &Renderer) -> bool {
    renderer.full().kinematic_ghost.cutout_pipelines().built()
}

/// The frame with `movers` ghosted, and nothing else moving.
fn ghosted(renderer: &mut Renderer, movers: &[(u32, Mat4)]) -> SceneTexels {
    set_ghosts(renderer, movers);
    scene_texels(renderer, head_on())
}

// The opaque twin's ghost fills the holes, and the twin itself, drawn, names
// them: it writes each texel's alpha beside its colour. A ghost is flat, so a
// carved gate's holes are its texture's.
#[test]
fn a_gates_ghost_shows_the_wall_through_its_holes_in_both_modes() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    install_ghosted(&mut renderer, FLAT, TextureSurface::Opaque);
    set_mover(&mut renderer, Some(pose()));
    let twin = scene_texels(&mut renderer, head_on());
    for (name, material) in [("flat", FLAT), ("carved", RELIEF)] {
        for mode in GhostTransparency::ALL {
            renderer.set_ghost_transparency(mode);
            install_ghosted(&mut renderer, material, TextureSurface::Opaque);
            let open = ghosted(&mut renderer, &[]);
            let solid = ghosted(&mut renderer, &[(MOVER, pose())]);
            install_ghosted(&mut renderer, material, CUTOUT);
            assert!(cutout_ghosts_built(&renderer));
            let cut = ghosted(&mut renderer, &[(MOVER, pose())]);
            dump_scene(&format!("ghost-gate-{name}-{mode:?}"), &cut);

            let (mut holes, mut bars) = (0, 0);
            for (index, texel) in twin.texels.iter().enumerate() {
                // Alpha stored as f16 cannot say which side of the cut a tie fell.
                if (texel.w - 0.5).abs() <= 0.01 {
                    continue;
                }
                let hole = texel.w < 0.5;
                let (open, solid) = (open.texels[index], solid.texels[index]);
                let expected = if hole { open } else { solid };
                assert!(
                    colour_gap(cut.texels[index], expected) < 1.0e-3,
                    "{name} {mode:?} {}, {}: {} for {expected}, a hole: {hole}",
                    index as u32 % FRAME,
                    index as u32 / FRAME,
                    cut.texels[index]
                );
                // Where the twin's ghost shows: dither drops half its pixels.
                if colour_gap(open, solid) > 0.05 {
                    if hole {
                        holes += 1;
                    } else {
                        bars += 1;
                    }
                }
            }
            eprintln!("[SeeThroughMover] ghost {name} {mode:?}: {holes} of hole, {bars} of bar");
            assert!(holes >= 600, "{name} {mode:?}: {holes} pixels of hole");
            assert!(bars >= 500, "{name} {mode:?}: {bars} pixels of bar");
        }
    }
    renderer.release_level_resources();
}

// A glass door's ghost takes its place from the door's faces, not from what its
// texture lets through, and shows the texel's colour as if it were solid.
#[test]
fn a_glass_doors_ghost_covers_every_pixel_an_opaque_doors_does() {
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    for mode in GhostTransparency::ALL {
        renderer.set_ghost_transparency(mode);
        install_ghosted(&mut renderer, FADE, TextureSurface::Opaque);
        let open = ghosted(&mut renderer, &[]);
        let solid = ghosted(&mut renderer, &[(MOVER, pose())]);
        install_ghosted(&mut renderer, FADE, TRANSLUCENT);
        let clear = ghosted(&mut renderer, &[(MOVER, pose())]);
        dump_scene(&format!("ghost-glass-{mode:?}"), &clear);
        assert!(clear.texels == solid.texels, "{mode:?}");
        // The texture's first strip is wholly clear.
        let column = |u| {
            let point = posed_texel(pose(), fence(1), STRIPS, Vec2::new(u, 2.0));
            pixel_at(head_on(), point, FRAME).x
        };
        let clear_columns = column(0.9)..=column(0.3);
        let over_clear = (0..solid.texels.len())
            .filter(|&index| clear_columns.contains(&(index as u32 % FRAME)))
            .filter(|&index| colour_gap(solid.texels[index], open.texels[index]) > 0.05)
            .count();
        eprintln!("[SeeThroughMover] glass ghost {mode:?}: {over_clear} over clear texels");
        assert!(
            over_clear >= 200,
            "{mode:?}: {over_clear} over clear texels"
        );
    }
    // Neither door has a hole to cut, so neither level builds what cuts one.
    assert!(!cutout_ghosts_built(&renderer));
    renderer.release_level_resources();
}

// A gate's ghost, farther and so drawn first, leaves the pass on its own depth
// pipeline: the opaque ghost after it must draw as if the gate were not in the
// level at all.
#[test]
fn an_opaque_movers_ghost_draws_as_it_does_with_the_gate_deleted() {
    const GATE: u32 = MOVER + 1;
    let Some(mut renderer) = glass_renderer() else {
        return;
    };
    let worn = [
        BACKDROP,
        plain(|_, _| [220, 110, 20, 255]),
        Worn {
            material: FLAT,
            surface: CUTOUT,
            ..BACKDROP
        },
    ];
    // +X is the frame's left.
    let slab = door_of(&[upright([0.3, 1.8], [-1.0, 1.0], 4.0, 1)]);
    let mut both = slab.clone();
    let mut gate = door_of(&[upright([-1.8, -0.3], [-1.0, 1.0], 5.0, 2)]);
    gate.movers[0].mover_id = GATE;
    both.movers.append(&mut gate.movers);
    for mode in GhostTransparency::ALL {
        renderer.set_ghost_transparency(mode);
        let mut frame = |geometry, ghosts: &[(u32, Mat4)]| {
            install(&mut renderer, &[backdrop(0)], &worn, None, &[]);
            install_movers(&mut renderer, geometry);
            set_mover(&mut renderer, None);
            ghosted(&mut renderer, ghosts)
        };
        let at = Mat4::IDENTITY;
        let open = frame(&slab, &[]);
        let alone = frame(&slab, &[(MOVER, at)]);
        let beside = frame(&both, &[(MOVER, at), (GATE, at)]);
        dump_scene(&format!("ghost-beside-gate-{mode:?}"), &beside);
        let (mut slab_pixels, mut gate_pixels) = (0, 0);
        for (index, shown) in beside.texels.iter().enumerate() {
            let (open, alone) = (open.texels[index], alone.texels[index]);
            if (index as u32 % FRAME) < FRAME / 2 {
                assert_eq!(*shown, alone, "{mode:?}: pixel {index}");
                slab_pixels += usize::from(colour_gap(alone, open) > 0.05);
            } else {
                gate_pixels += usize::from(colour_gap(*shown, open) > 0.05);
            }
        }
        eprintln!("[SeeThroughMover] ghosts {mode:?}: slab {slab_pixels}, gate {gate_pixels}");
        assert!(
            slab_pixels >= 200,
            "{mode:?}: the slab covers {slab_pixels}"
        );
        assert!(gate_pixels >= 60, "{mode:?}: the gate covers {gate_pixels}");
    }
    renderer.release_level_resources();
}
