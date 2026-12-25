// Kinematic ghost shader contract: naga validation, the 80-byte instance layout, the
// sampling copy pinned to the mover pass's, and the shared look helper.
// See: context/lib/rendering_pipeline.md §7.9, §8

use super::*;
use crate::render::ghost_pipeline::{ghost_depth_pipeline_state, ghost_pipeline_state};
use postretro_render_cpu::ghost_instance::KINEMATIC_GHOST_INSTANCE_SIZE;

/// `fn <name>` through its closing brace, by brace depth.
pub(crate) fn wgsl_fn<'a>(source: &'a str, name: &str) -> &'a str {
    let start = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("shader declares fn {name}"));
    let body = source[start..].find('{').expect("fn has a body") + start;
    let mut depth = 0usize;
    for (offset, ch) in source[body..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &source[start..body + offset + 1];
                }
            }
            _ => {}
        }
    }
    panic!("fn {name} closes its body");
}

pub(crate) fn validate(source: &str) -> naga::Module {
    let module = naga::front::wgsl::parse_str(source).expect("ghost shader parses");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("ghost shader passes naga validation");
    module
}

pub(crate) fn struct_span(module: &naga::Module, name: &str) -> u32 {
    module
        .types
        .iter()
        .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
            (Some(found), naga::TypeInner::Struct { span, .. }) if found == name => Some(*span),
            _ => None,
        })
        .unwrap_or_else(|| panic!("shader declares struct {name}"))
}

pub(crate) fn bound_groups(module: &naga::Module) -> std::collections::BTreeSet<u32> {
    module
        .global_variables
        .iter()
        .filter_map(|(_, var)| var.binding.as_ref().map(|binding| binding.group))
        .collect()
}

#[test]
fn kinematic_ghost_wgsl_validates_with_both_mode_entries_and_binds_no_lighting() {
    let module = validate(KINEMATIC_GHOST_SHADER_SOURCE);
    for mode in GhostTransparency::ALL {
        let depth = wgpu::TextureFormat::Depth32Float;
        for state in [
            ghost_pipeline_state(mode, depth),
            ghost_depth_pipeline_state(mode, depth),
            ghost_cutout_depth_pipeline_state(mode, depth),
        ] {
            let entry = state.fragment_entry;
            assert!(
                module
                    .entry_points
                    .iter()
                    .any(|ep| ep.name == entry && ep.stage == naga::ShaderStage::Fragment),
                "{mode:?} entry {entry}"
            );
        }
    }
    assert_eq!(
        bound_groups(&module),
        [0, 1, 2].into_iter().collect(),
        "camera, world material and ghost instances only"
    );
}

// A gate's ghost is cut where the gate's own depth is, at half alpha, and by one
// test in both modes. The colour entries drop nothing for a hole: the depth
// draw's missing depth does it.
#[test]
fn a_ghosts_two_cutout_depth_entries_share_the_movers_alpha_cut() {
    let hole = wgsl_fn(KINEMATIC_GHOST_SHADER_SOURCE, "ghost_hole");
    assert!(hole.contains("ghost_base(uv).a < 0.5"));
    assert!(crate::render::cutout_depth::cutout_depth_shader_source().contains(".a < 0.5"));
    for entry in ["fs_blend_cutout_depth", "fs_dither_cutout_depth"] {
        assert!(wgsl_fn(KINEMATIC_GHOST_SHADER_SOURCE, entry).contains("ghost_hole(in.uv)"));
    }
    for entry in ["fs_blend", "fs_dither", "fs_blend_depth", "fs_dither_depth"] {
        assert!(!wgsl_fn(KINEMATIC_GHOST_SHADER_SOURCE, entry).contains("ghost_hole"));
    }
}

#[test]
fn kinematic_ghost_instance_struct_matches_the_cpu_packing() {
    let module = validate(KINEMATIC_GHOST_SHADER_SOURCE);
    assert_eq!(
        struct_span(&module, "Instance") as usize,
        KINEMATIC_GHOST_INSTANCE_SIZE
    );
}

// The ghost samples its mover's texels exactly as the mover pass does: the
// same wrapper, around the one shared reconstruction both compose.
#[test]
fn kinematic_ghost_sample_post_retro_matches_the_mover_pass_copy() {
    assert_eq!(
        wgsl_fn(KINEMATIC_GHOST_SHADER_SOURCE, "sample_post_retro"),
        wgsl_fn(
            super::super::kinematic_brush::composed_shader_source(),
            "sample_post_retro"
        )
    );
    assert!(
        wgsl_fn(KINEMATIC_GHOST_SHADER_SOURCE, "sample_post_retro")
            .contains("post_retro_texel_uv(uv, dims, ddx, ddy)")
    );
    assert!(!include_str!("../shaders/kinematic_ghost.wgsl").contains("fn post_retro_texel_uv("));
    assert_eq!(
        KINEMATIC_GHOST_SHADER_SOURCE
            .matches("fn post_retro_texel_uv(")
            .count(),
        1,
        "the ghost composes material_shading.wgsl's reconstruction once"
    );
}

// The look helpers live once, in `ghost_look.wgsl`, and the threshold once, in
// `screen_door.wgsl`; no ghost shader carries a second copy to drift.
#[test]
fn ghost_shaders_share_one_copy_of_the_look_helpers() {
    let look = include_str!("../shaders/ghost_look.wgsl");
    let screen_door = include_str!("../shaders/screen_door.wgsl");
    for (name, source) in [
        ("skinned", include_str!("../shaders/skinned_ghost.wgsl")),
        ("kinematic", include_str!("../shaders/kinematic_ghost.wgsl")),
        ("billboard", include_str!("../shaders/billboard_ghost.wgsl")),
    ] {
        for (helper, function) in [
            (look, "ghost_shade"),
            (look, "ghost_opacity"),
            (screen_door, "screen_door_threshold"),
        ] {
            assert!(helper.contains(&format!("fn {function}(")));
            assert!(
                !source.contains(&format!("fn {function}(")),
                "{name} ghost shader redeclares {function}"
            );
        }
    }
}
