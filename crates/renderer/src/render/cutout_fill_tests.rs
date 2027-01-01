// The cutout copies' contract: valid WGSL over the bindings they replace, one
// march and one fill in all of them and the pre-pass, the CPU mirror's numbers,
// and no trace of either in any other shader.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.3

use postretro_render_cpu::surface_depth as sd;

use super::*;
use crate::render::cutout_depth::cutout_depth_shader_source;
use crate::render::kinematic_ghost::tests::{validate, wgsl_fn};

/// `source` without comments, runs of whitespace as one space.
fn normalized(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

fn squashed(source: &str) -> String {
    normalized(source).split_whitespace().collect()
}

/// Every shader that reads the fill.
fn cutout_sources() -> [(&'static str, String); 5] {
    [
        ("pre-pass", cutout_depth_shader_source()),
        ("forward", cutout_forward_source(true)),
        ("forward, no cube arrays", cutout_forward_source(false)),
        ("overlay", cutout_overlay_source()),
        ("floor march", cutout_floor_march_source()),
    ]
}

fn bindings(module: &naga::Module) -> Vec<(u32, u32)> {
    let mut declared: Vec<_> = module
        .global_variables
        .iter()
        .filter_map(|(_, var)| var.binding.as_ref())
        .map(|binding| (binding.group, binding.binding))
        .collect();
    declared.sort_unstable();
    declared
}

#[test]
fn cutout_copies_validate_over_the_bindings_they_replace() {
    let no_cube = strip_point_shadow_cube(SHADER_SOURCE);
    let originals = [
        SHADER_SOURCE,
        no_cube.as_str(),
        GLOSSY_OVERLAY_SHADER_SOURCE,
        GLOSSY_FLOOR_MARCH_SHADER_SOURCE,
    ];
    let copies = cutout_sources();
    validate(&copies[0].1);
    for ((label, copy), original) in copies[1..].iter().zip(originals) {
        assert_eq!(
            bindings(&validate(copy)),
            bindings(&validate(original)),
            "{label}"
        );
    }
}

#[test]
fn cutout_copies_hold_every_entry_their_pipelines_name() {
    let sources = cutout_sources();
    let entries = |source: &str| -> Vec<String> {
        validate(source)
            .entry_points
            .iter()
            .map(|entry| entry.name.clone())
            .collect()
    };
    let march = GlossyOverlayForm::March;
    let overlay = GLOSSY_STYLES.map(|style| [march.entry(style), march.floor_entry(style)]);
    for (index, named) in [
        (
            1,
            vec![
                "fs_main",
                "fs_main_highlight_free",
                "fs_main_static_diffuse",
                "fs_main_static_diffuse_highlight_free",
            ],
        ),
        (3, overlay.concat()),
        (4, GLOSSY_STYLES.map(cut_entry).to_vec()),
    ] {
        let declared = entries(&sources[index].1);
        for name in named {
            assert!(
                declared.iter().any(|entry| entry == name),
                "{}: {name}",
                sources[index].0
            );
        }
    }
}

// The pre-pass decides which pixels are bar; every later pass must shade the
// texel, and the fill, it decided by.
#[test]
fn every_cutout_shader_marches_and_fills_by_one_text() {
    let sources = cutout_sources();
    for function in [
        "surface_depth_resolve",
        "surface_depth_lod_fade",
        "surface_depth_distance_fade",
        "cutout_closing_reach",
        "cutout_fill",
        "cutout_lod_fade",
    ] {
        let decided = wgsl_fn(&sources[0].1, function);
        for (label, source) in &sources[1..] {
            assert_eq!(wgsl_fn(source, function), decided, "{label}: {function}");
        }
    }
    // The march fades by the fill it is handed, which each caller works out from
    // the inputs it hands beside it: the pre-pass and forward once a fragment.
    let march = squashed(wgsl_fn(&sources[0].1, "surface_depth_resolve"));
    assert!(march.starts_with("fnsurface_depth_resolve(cutout_amount:f32,uv:vec2<f32>,"));
    assert!(march.contains("cutout_lod_fade(lod,cutout_amount),"));
    for (label, source) in &sources[..3] {
        let source = squashed(source);
        assert!(
            source.contains(
                "letcutout=cutout_fill(ddx,ddy,ddx_world,ddy_world,mesh_n,V,view_distance);\
                 letdepth=surface_depth_resolve(cutout.amount,in.uv,in.world_position,mesh_n,\
                 V,view_distance,ddx,ddy,ddx_world,ddy_world,);"
            ),
            "{label}"
        );
        // The definition and that call.
        assert_eq!(source.matches("cutout_fill(").count(), 2, "{label}");
    }
    for (label, source) in &sources[3..] {
        assert!(
            squashed(wgsl_fn(source, "glossy_overlay_march")).contains(
                "letcutout=cutout_fill(d.ddx,d.ddy,d.ddx_world,d.ddy_world,mesh_n,\
                 normalize(view_vector),length(view_vector));\
                 returnsurface_depth_resolve(cutout.amount,in.uv,in.world_position,mesh_n,\
                 normalize(view_vector),length(view_vector),d.ddx,d.ddy,d.ddx_world,d.ddy_world);"
            ),
            "{label}"
        );
    }
    // Both cuts ask the same question of the same inputs.
    assert!(squashed(&sources[0].1).contains(
        "letshade_uv=depth.uv;ifcutout.amount<=0.0&&\
         sample_post_retro(base_texture,aniso_sampler,shade_uv,ddx,ddy).a<0.5{discard;}"
    ));
    assert_eq!(
        squashed(wgsl_fn(&sources[4].1, "glossy_floor_in_hole")),
        "fnglossy_floor_in_hole(in:GlossyVertexOutput)->bool{\
         letd=glossy_floor_derivatives(in);\
         letuv=glossy_overlay_depth(in,d,true).uv;\
         letview_vector=uniforms.camera_position-in.world_position;\
         letcutout=cutout_fill(d.ddx,d.ddy,d.ddx_world,d.ddy_world,\
         normalize(in.world_normal),normalize(view_vector),length(view_vector));\
         returncutout.amount<=0.0&&\
         sample_post_retro(base_texture,aniso_sampler,uv,d.ddx,d.ddy).a<0.5;}"
    );
}

// The march's shape sets how drivers allocate registers in every shader that
// carries it, so the fill stays out of all but the cutout's.
#[test]
fn no_other_shader_carries_the_fill() {
    let glass = crate::render::sorted_stage::pipeline::glass_shader_source(true);
    let glass_movers = crate::render::kinematic_brush::glass_mover_source(true);
    for (label, source) in [
        ("forward", SHADER_SOURCE),
        ("glass", glass.as_str()),
        ("overlay", GLOSSY_OVERLAY_SHADER_SOURCE),
        ("floor march", GLOSSY_FLOOR_MARCH_SHADER_SOURCE),
        (
            "movers",
            crate::render::kinematic_brush::composed_shader_source(),
        ),
        ("glass movers", glass_movers.as_str()),
    ] {
        assert!(!normalized(source).contains("cutout_"), "{label}");
    }
}

/// The literal of `const name: ty` in the fill's shader.
fn declared(name: &str, ty: &str) -> String {
    let code = normalized(CUTOUT_FILL_SHADER);
    let declaration = format!("const {name}: {ty} = ");
    let at = code
        .find(&declaration)
        .unwrap_or_else(|| panic!("the shader declares {name}"));
    let literal = &code[at + declaration.len()..];
    literal[..literal.find(';').expect("the constant closes")].to_owned()
}

#[test]
fn fill_constants_match_the_cpu_mirror() {
    for (name, value) in [
        ("CUTOUT_COVERAGE_SHIFT", sd::CUTOUT_COVERAGE_SHIFT),
        ("CUTOUT_COVERAGE_MASK", sd::CUTOUT_COVERAGE_MASK),
        ("CUTOUT_REACH_U_SHIFT", sd::CUTOUT_REACH_U_SHIFT),
        ("CUTOUT_REACH_V_SHIFT", sd::CUTOUT_REACH_V_SHIFT),
        ("CUTOUT_REACH_MASK", sd::CUTOUT_REACH_MASK),
    ] {
        let literal = declared(name, "u32");
        let digits = literal.strip_suffix('u').expect("a u32 literal");
        let parsed = match digits.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16),
            None => digits.parse(),
        };
        assert_eq!(parsed.expect("the literal parses"), value, "{name}");
    }
    for (name, value) in [
        ("CUTOUT_FILL_LOD_START", sd::CUTOUT_FILL_LOD_START),
        ("CUTOUT_FILL_LOD_RANGE", sd::CUTOUT_FILL_LOD_RANGE),
        ("CUTOUT_FADE_LOD_START", sd::CUTOUT_FADE_LOD_START),
        ("CUTOUT_FADE_LOD_RANGE", sd::CUTOUT_FADE_LOD_RANGE),
    ] {
        let parsed: f32 = declared(name, "f32").parse().expect("the literal parses");
        assert!((parsed - value).abs() < 1.0e-6, "{name}: {parsed}");
    }
}

// Each statement has its Rust twin in `surface_depth/cutout.rs`, tested there.
#[test]
fn fill_arithmetic_matches_the_cpu_mirror() {
    let code = normalized(CUTOUT_FILL_SHADER);
    for pin in [
        "if !(lod > CUTOUT_FILL_LOD_START) { return open; }",
        "if reach.x > 0.0 && travel.x >= reach.x { struck = reach.x / travel.x; }",
        "if reach.y > 0.0 && travel.y >= reach.y { struck = min(struck, reach.y / travel.y); }",
        "if !(struck <= 1.0) { return open; }",
        "return CutoutFill( min((lod - CUTOUT_FILL_LOD_START) / CUTOUT_FILL_LOD_RANGE, 1.0), \
         0.5 * struck * band, );",
        // Every cutout's fade: it asks nothing about the closing reach.
        "fn cutout_lod_fade(lod: f32, amount: f32) -> f32 { \
         if amount >= 1.0 { return 0.0; } if amount > 0.0 { return 1.0; } \
         return clamp(1.0 - (lod - CUTOUT_FADE_LOD_START) / CUTOUT_FADE_LOD_RANGE, 0.0, 1.0); }",
        "return 1.0 + (cutout_coverage() - 1.0) * fill.amount;",
        "walls = 1.0 - SURFACE_DEPTH_AO_STRENGTH * clamp(fill.wall_drop, 0.0, 1.0);",
        "return mix(marched, bars + (1.0 - bars) * walls, fill.amount);",
    ] {
        assert!(code.contains(pin), "missing `{pin}`");
    }
    // The frame and scale are the march's: the same guards, less its fade.
    let resolve = normalized(wgsl_fn(
        include_str!("../shaders/surface_depth.wgsl"),
        "surface_depth_resolve",
    ));
    for shared in [
        "let det = ddx_uv.x * ddy_uv.y - ddx_uv.y * ddy_uv.x;",
        "let w_u = (ddx_world * ddy_uv.y - ddy_world * ddx_uv.y) / det;",
        "let w_v = (ddy_world * ddx_uv.x - ddx_world * ddy_uv.x) / det;",
        "let t_raw = w_u - geo_normal * dot(w_u, geo_normal);",
        "let b_raw = w_v - geo_normal * dot(w_v, geo_normal);",
    ] {
        assert!(code.contains(shared), "the fill: `{shared}`");
        assert!(resolve.contains(shared), "the march: `{shared}`");
    }
}

// Source half of a hitch-free draw: each pass that switches to a copy takes it
// from here, and every level build readies them before its set is filed.
#[test]
fn every_level_build_prepares_the_copies_and_every_pass_draws_through_them() {
    let build = squashed(include_str!("level_build/builder.rs"));
    let filed = "set.install_textures(textures);\
                 ifshared.state().ended(){\
                 upload.device.calls().time(\"free\",||drop(set));\
                 returnOk(PartDone::Skipped);}\
                 shared.context.cutout_fill.prepare(&upload.device,&set);\
                 shared.context.see_through_movers.prepare(&upload.device,&set);\
                 shared.context.cutout_ghosts.prepare(&upload.device,&set);\
                 letmutstate=shared.state();";
    assert_eq!(build.matches(filed).count(), 1);
    let oracle = squashed(include_str!("renderer_resources.rs"));
    let filed = "level.install_textures(textures);\
                 context.cutout_fill.prepare(&context.device,&level);\
                 context.see_through_movers.prepare(&context.device,&level);\
                 context.cutout_ghosts.prepare(&context.device,&level);";
    assert_eq!(oracle.matches(filed).count(), 1);
    for (file, source, copies) in [
        (
            "renderer_forward_frame.rs",
            include_str!("renderer_forward_frame.rs"),
            &[
                "letfilled_masked=cutout_fill.masked(highlight_free.is_some());",
                "letfilled_written=cutout_fill.written(highlight_free.is_some());",
                "letfilled=cutout_fill.one_output();",
            ][..],
        ),
        (
            "planar_reflection/record.rs",
            include_str!("planar_reflection/record.rs"),
            &["letfilled=full.cutout_fill.one_output();"][..],
        ),
        (
            "glossy_overlay.rs",
            include_str!("glossy_overlay.rs"),
            &["letfilled=cutout_fill.overlay(style,floor_layer);"][..],
        ),
        (
            "glossy_floor/march.rs",
            include_str!("glossy_floor/march.rs"),
            &["letfilled=cutout_fill.floor_march(style);"][..],
        ),
    ] {
        let source = squashed(source);
        for copy in copies {
            assert_eq!(source.matches(copy).count(), 1, "{file}: {copy}");
        }
    }
}
