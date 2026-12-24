//! Adapter-backed proof of capture's opt-in first-person pass: it draws the viewmodel instances
//! when asked, and changes no byte of a capture that has none or does not ask.
//! See: context/lib/rendering_pipeline.md §7.8, §9

use glam::{Mat4, UVec2, Vec3};
use postretro_level_loader::ShDrainBatch;
use postretro_render_cpu::mesh_instances::{MeshInstanceInput, MeshPresentation};
use postretro_visibility::{CameraCullVisibility, VisibilityPath, VisibleCells};

use super::fluid_reflection_frame_test_fixtures::{FRAME, pixels, rgb, view_from};
use super::ghost_depth_frame_test::install_skinned_model;
use super::glossy_floor_frame_test_fixtures::{GLOSSY_BROAD_TINTED, install_room};
use super::glossy_overlay_frame_test_fixtures::renderer;
use super::glossy_overlay_guard_frame_test::{CHARACTER, character_at, character_quads};
use super::{ClearColor, FirstPersonPass, Renderer, ShLanding, ShSampleRegionSets};

const EYE: Vec3 = Vec3::new(0.0, 1.0, 2.0);

/// The weapon: the fixture quad shrunk to 0.28 m × 0.36 m, a metre ahead of
/// the eye and centred on its axis.
fn weapon() -> MeshInstanceInput {
    MeshInstanceInput {
        transform: Mat4::from_translation(EYE + Vec3::new(0.0, -0.18, 1.0))
            * Mat4::from_scale(Vec3::splat(0.2)),
        presentation: MeshPresentation::Viewmodel,
        ..character_at(Vec3::ZERO)
    }
}

fn frame(
    renderer: &mut Renderer,
    draws: &[MeshInstanceInput],
    first_person: FirstPersonPass,
) -> Vec<u8> {
    let view = view_from(EYE, EYE + Vec3::Z);
    renderer.set_mesh_draws(draws);
    renderer.update_viewmodel_view_projection(
        1.0,
        glam::camera::rh::view::look_at_mat4(EYE, EYE + Vec3::Z, Vec3::Y),
    );
    let all = VisibleCells::DrawAll;
    let scope = renderer
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let captured = renderer
        .capture_frame_indirect(
            CameraCullVisibility {
                cells: &all,
                path: VisibilityPath::EmptyWorldFallback,
            },
            &[],
            &[],
            &[],
            ShSampleRegionSets {
                visible_cells: &all,
                fog_cells: &[],
                movers: &[],
            },
            None,
            view.view_proj,
            view.eye,
            &[],
            &[],
            1.0,
            ClearColor {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            },
            true,
            first_person,
            ShLanding::Whole,
            ShDrainBatch::default(),
        )
        .expect("capture drains")
        .frame
        .expect("capture records");
    let error = pollster::block_on(scope.pop());
    assert!(
        error.is_none(),
        "the frame raised a validation error: {error:?}"
    );
    captured
}

#[test]
fn capture_draws_the_viewmodel_only_when_asked() {
    use FirstPersonPass::{Omit, Record};
    let Some(mut renderer) = renderer() else {
        return;
    };
    install_room(&mut renderer, GLOSSY_BROAD_TINTED);
    install_skinned_model(&mut renderer, CHARACTER, &character_quads());

    let bare = frame(&mut renderer, &[], Omit);
    assert!(
        frame(&mut renderer, &[], Record) == bare,
        "with no weapon the pass changes nothing"
    );
    assert!(
        frame(&mut renderer, &[weapon()], Omit) == bare,
        "a capture that does not ask shows no weapon"
    );

    let armed = frame(&mut renderer, &[weapon()], Record);
    let changed: Vec<UVec2> = pixels()
        .filter(|&pixel| rgb(&armed, pixel) != rgb(&bare, pixel))
        .collect();
    assert!(
        changed.len() >= 64,
        "the weapon shows ({} pixels)",
        changed.len()
    );
    // The weapon covers the middle of the frame; the world around it stands.
    let middle = FRAME / 8..FRAME - FRAME / 8;
    assert!(
        changed
            .iter()
            .all(|pixel| middle.contains(&pixel.x) && middle.contains(&pixel.y)),
        "only the weapon's pixels change"
    );
    renderer.release_level_resources();
}
