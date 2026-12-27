// Billboard WGSL parse, validation, layout and source-marker tests.

use postretro_render_cpu::smoke::{SPRITE_INSTANCE_MEMBERS, SPRITE_INSTANCE_SIZE};

use super::super::SPRITE_DRAW_PARAMS_SIZE;
use super::super::grid::SPRITE_GRID_SIZE;
use super::super::pass::BILLBOARD_SHADER_SOURCE;

/// Billboard shader must parse cleanly and declare the expected entry
/// points. Parses the full concatenated source so the shared helpers'
/// compilation in this pipeline is covered. Catches WGSL regressions before
/// they reach pipeline creation.
#[test]
fn billboard_wgsl_parses() {
    let module = naga::front::wgsl::parse_str(BILLBOARD_SHADER_SOURCE)
        .expect("billboard shader should parse as WGSL");
    let mut entries: Vec<(&str, naga::ShaderStage)> = module
        .entry_points
        .iter()
        .map(|entry| (entry.name.as_str(), entry.stage))
        .collect();
    entries.sort_unstable_by_key(|(name, _)| *name);
    assert_eq!(
        entries,
        [
            ("fs_cutout", naga::ShaderStage::Fragment),
            ("fs_cutout_highlight_free", naga::ShaderStage::Fragment),
            ("fs_main", naga::ShaderStage::Fragment),
            ("vs_cutout", naga::ShaderStage::Vertex),
            ("vs_main", naga::ShaderStage::Vertex),
        ]
    );
}

/// The full billboard pipeline source must pass naga's validation, including
/// control-flow uniformity. `parse_str` alone does not enforce this; a future
/// edit that breaks a shared helper's compilation in the billboard pipeline is
/// caught here at `cargo test` time, before GPU pipeline creation.
#[test]
fn billboard_wgsl_passes_naga_validation() {
    let module =
        naga::front::wgsl::parse_str(BILLBOARD_SHADER_SOURCE).expect("billboard shader must parse");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("billboard shader must pass naga validation");
}

/// The byte size of a struct in the billboard source, and each member's name
/// and offset. Parses the full concatenated source: `billboard.wgsl` references
/// symbols from `sh_sample.wgsl` and cannot parse standalone.
fn struct_layout(name: &str) -> (usize, Vec<(String, usize)>) {
    let module = naga::front::wgsl::parse_str(BILLBOARD_SHADER_SOURCE).unwrap();
    module
        .types
        .iter()
        .find_map(|(_, ty)| match &ty.inner {
            naga::TypeInner::Struct { members, span } if ty.name.as_deref() == Some(name) => {
                let members = members
                    .iter()
                    .map(|member| {
                        let name = member.name.clone().expect("a named member");
                        (name, member.offset as usize)
                    })
                    .collect();
                Some((*span as usize, members))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("billboard.wgsl should declare struct {name}"))
}

/// The `SpriteInstance` WGSL struct must match the CPU-side byte layout.
#[test]
fn billboard_wgsl_sprite_instance_layout_matches_cpu() {
    let (span, members) = struct_layout("SpriteInstance");
    assert_eq!(span, SPRITE_INSTANCE_SIZE);
    let packed = SPRITE_INSTANCE_MEMBERS.map(|(name, offset)| (name.to_owned(), offset));
    assert_eq!(members, packed);
}

#[test]
fn billboard_wgsl_draw_params_layout_matches_cpu() {
    let (span, members) = struct_layout("SpriteDrawParams");
    assert_eq!(span, SPRITE_DRAW_PARAMS_SIZE);
    let packed = [
        ("spec_intensity", 0),
        ("spec_exponent", 4),
        ("shimmer", 8),
        ("pad", 12),
    ];
    assert_eq!(
        members,
        packed.map(|(name, offset)| (name.to_owned(), offset))
    );
}

#[test]
fn billboard_wgsl_sprite_grid_layout_matches_cpu() {
    let (span, members) = struct_layout("SpriteGrid");
    assert_eq!(span, SPRITE_GRID_SIZE);
    assert_eq!(members[0], ("pixels_per_meter".to_owned(), 0));
}

#[test]
fn billboard_fragment_adds_emissive_without_a_light_term_mask_gate() {
    let fragment = include_str!("../../../shaders/billboard.wgsl")
        .split("@fragment\nfn fs_main")
        .nth(1)
        .expect("billboard shader must define fs_main");

    assert!(fragment.contains("let emissive_rgb = albedo.rgb * in.color_emissive.a * in.opacity;"));
    assert!(fragment.contains("(lit_rgb + emissive_rgb) * alpha"));
    assert!(!fragment.contains("light_term_mask"));
}

#[test]
fn billboard_emissive_obeys_instance_opacity() {
    // Regression: emissive RGB survived at full strength when opacity was zero,
    // even though the billboard's alpha and scene-lit contribution vanished.
    let fragment = include_str!("../../../shaders/billboard.wgsl")
        .split("@fragment\nfn fs_main")
        .nth(1)
        .expect("billboard shader must define fs_main");
    assert!(
        fragment.contains("let emissive_rgb = albedo.rgb * in.color_emissive.a * in.opacity;"),
        "billboard emissive must use the same instance opacity as scene-lit RGB"
    );
}

#[test]
fn billboard_shader_samples_the_flat_frame_array_layer() {
    let shader = include_str!("../../../shaders/billboard.wgsl");
    assert!(shader.contains("var sprite_texture: texture_2d_array<f32>;"));
    assert!(shader.contains("var sprite_specular: texture_2d_array<f32>;"));
    assert!(shader.contains("var sprite_normal: texture_2d_array<f32>;"));
    assert!(shader.contains("@location(4) @interpolate(flat) frame_idx: u32,"));
    assert!(shader.contains("@location(5) @interpolate(flat) turn: vec2<f32>,"));
    assert!(shader.contains("out.uv = placed.uv;"));
    assert!(shader.contains("out.frame_idx = inst.opacity_frame >> 16u;"));
    assert!(shader.contains("layer: u32,"));
    assert!(shader.contains("textureDimensions(tex, 0)"));
    assert!(shader.contains("textureSampleGrad(tex, samp, uv_recon, i32(layer), ddx, ddy);"));
    assert_eq!(
        shader
            .matches("point.uv,\n        in.frame_idx,\n        point.ddx,")
            .count(),
        3,
        "colour, normal and mask are read at one point of the frame's own layer"
    );
}
