// The see-through mover copies' contract: the opaque mover's own text unmoved,
// valid WGSL over the bindings the copies replace, one march and one fill with
// the pre-pass that cuts them, their stages' bindings within device limits, and
// which pipelines a level's movers ask for.
// See: context/lib/testing_guide.md · context/lib/rendering_pipeline.md §7.3

use super::*;
use crate::render::cutout_depth::tests::stage_counts;
use crate::render::cutout_fill::cutout_forward_source;
use crate::render::kinematic_brush::{
    KinematicBrushPass, instance_bind_group_layout_entry, light_bind_group_layout_entries,
};
use crate::render::kinematic_ghost::tests::{validate, wgsl_fn};
use crate::render::pipeline_layout::{
    material_bind_group_layout_entries, uniform_bind_group_layout_entries,
};
use crate::render::sh_volume;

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

/// FNV-1a, 64 bits.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

// The opaque mover sits a few registers under the cliff
// (rendering_pipeline.md §7.3, Mover register cliff), so a see-through mover
// may change none of its code. Comments and layout are free.
#[test]
fn the_opaque_mover_shader_keeps_the_code_its_registers_were_screened_with() {
    assert_eq!(
        fnv(&normalized(SHADER_SOURCE)),
        0x2027_90d4_c50f_5751,
        "the opaque mover's WGSL changed: screen every mover entry with \
         tools/metal_register_screen/screen_mover.sh, then pin the new text here"
    );
}

/// The module-scope functions `source` declares.
fn functions(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.strip_prefix("fn "))
        .map(|rest| rest.split('(').next().unwrap_or_default())
        .collect()
}

/// The mover shader's functions whose text `copy` changes or drops, in order.
fn changed(copy: &str) -> Vec<&'static str> {
    let held = functions(copy);
    functions(SHADER_SOURCE)
        .into_iter()
        .filter(|name| !held.contains(name) || wgsl_fn(copy, name) != wgsl_fn(SHADER_SOURCE, name))
        .collect()
}

// Each copy is the mover shader but for the functions its edits name, its
// vertex stage among the rest: the colour draw's `Equal` rests on one clip path.
#[test]
fn each_copy_changes_only_the_functions_its_edits_name() {
    let cutout = cutout_mover_source(true);
    let mut names = changed(&cutout);
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "accumulate_smooth_direct",
            "fs_pixel",
            "fs_pixel_highlight_free",
            "fs_smooth",
            "fs_smooth_highlight_free",
            "mover_light_diffuse",
            "mover_surface",
            "mover_texel_specular",
            "surface_depth_resolve",
        ]
    );
    let glass = glass_mover_source(true);
    let mut names = changed(&glass);
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "accumulate_pixel_direct",
            "fs_pixel",
            "fs_smooth",
            "mover_pixel_fragment",
            "mover_smooth_fragment",
        ]
    );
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
fn mover_copies_validate_over_the_bindings_they_replace_and_hold_their_entries() {
    for cube in [true, false] {
        let own = bindings(&validate(&for_adapter(SHADER_SOURCE.to_owned(), cube)));
        let cutout = validate(&cutout_mover_source(cube));
        let glass = validate(&glass_mover_source(cube));
        assert_eq!(bindings(&cutout), own, "cube arrays {cube}: cutout");
        assert_eq!(bindings(&glass), own, "cube arrays {cube}: glass");
        let declares = |module: &naga::Module, name: &str| {
            module
                .entry_points
                .iter()
                .any(|entry| entry.name == name && entry.stage == naga::ShaderStage::Fragment)
        };
        for style in SpecularStyle::ALL {
            for outputs in [ColourOutputs::Colour, ColourOutputs::HighlightFree] {
                let entry = cutout_fragment_entry(style, outputs);
                assert!(declares(&cutout, entry), "cube arrays {cube}: {entry}");
            }
            let entry = glass_fragment_entry(style);
            assert!(declares(&glass, entry), "cube arrays {cube}: {entry}");
        }
    }
    let depth = validate(&cutout_mover_depth_source());
    assert_eq!(bindings(&depth), [(0, 0), (1, 0), (1, 2), (1, 3), (1, 5)]);
}

/// `function`'s body from its first derivative to the UV it shades at.
fn march_head(source: &str, function: &str) -> String {
    const END: &str = "letshade_uv=depth.uv;";
    let body = squashed(wgsl_fn(source, function));
    let start = body
        .find("letddx=dpdx(in.uv);")
        .expect("derivatives come first");
    let end = body.find(END).expect("the march sets the shaded UV") + END.len();
    body[start..end].to_owned()
}

// The cut must fall on the texel the colour draw shades, or a carved gate loses
// pixels at its bars' edges: one march, one fill, one set of inputs.
#[test]
fn a_mover_cutout_marches_and_fills_as_its_depth_was_cut() {
    let depth = cutout_mover_depth_source();
    let copy = cutout_mover_source(true);
    for function in [
        "surface_depth_resolve",
        "surface_depth_lod_fade",
        "surface_depth_distance_fade",
        "cutout_closing_reach",
        "cutout_fill",
        "cutout_lod_fade",
    ] {
        assert_eq!(wgsl_fn(&copy, function), wgsl_fn(&depth, function));
    }
    assert_eq!(
        normalized(wgsl_fn(&copy, "sample_post_retro")),
        normalized(wgsl_fn(&depth, "sample_post_retro"))
    );
    let head = march_head(&copy, "mover_surface");
    assert!(head.contains("cutout_fill(") && head.contains("surface_depth_resolve(cutout.amount,"));
    // One buffer, under the name each shader gives it.
    assert_eq!(
        head.replace("camera.camera_position", "uniforms.camera_position"),
        march_head(&depth, "fs_main")
    );
    for source in [&depth, &copy] {
        assert!(squashed(source).contains(
            "structMaterialUniform{shininess:f32,emissive_strength:f32,\
             surface_depth_peak_raise:f32,surface_depth_trough:f32,surface_depth_meters:f32,\
             surface_depth_fade_distance:f32,surface_depth_quantize_levels:f32,\
             surface_depth_march:u32,};"
        ));
    }
    // The shared text alone decides coverage: neither copy cuts for itself.
    assert_eq!(normalized(&depth).matches("discard;").count(), 1);
    assert!(!normalized(&copy).contains("discard"));
    assert!(!normalized(&glass_mover_source(true)).contains("discard"));
}

/// One stage input or output: its slot, name, type and interpolation.
type Varying = (
    u32,
    String,
    naga::TypeInner,
    Option<naga::Interpolation>,
    Option<naga::Sampling>,
);

/// The varyings of the struct at `ty`, by slot.
fn varyings(module: &naga::Module, ty: naga::Handle<naga::Type>) -> Vec<Varying> {
    let naga::TypeInner::Struct { members, .. } = &module.types[ty].inner else {
        panic!("a stage's varyings are one struct");
    };
    let mut slots: Vec<_> = members
        .iter()
        .filter_map(|member| match &member.binding {
            Some(naga::Binding::Location {
                location,
                interpolation,
                sampling,
                ..
            }) => Some((
                *location,
                member.name.clone().unwrap_or_default(),
                module.types[member.ty].inner.clone(),
                *interpolation,
                *sampling,
            )),
            _ => None,
        })
        .collect();
    slots.sort_by_key(|varying| varying.0);
    slots
}

// The cutout depth pipeline takes its vertex stage from the mover's module and
// its fragment stage from the static sweep's. Every slot the sweep reads must
// hold the varying of that name, or the march reads another vector.
#[test]
fn the_cutout_depth_fragment_reads_what_the_movers_vertex_stage_writes() {
    let movers = validate(SHADER_SOURCE);
    let depth = validate(&cutout_mover_depth_source());
    let entry = |module: &naga::Module, name: &str| {
        module
            .entry_points
            .iter()
            .position(|entry| entry.name == name)
            .unwrap_or_else(|| panic!("the shader declares {name}"))
    };
    let vertex = &movers.entry_points[entry(&movers, "vs_main")].function;
    let written = varyings(&movers, vertex.result.as_ref().expect("a position").ty);
    let fragment = &depth.entry_points[entry(&depth, "fs_main")].function;
    let read = varyings(&depth, fragment.arguments[0].ty);
    assert_eq!(read.len(), 3);
    for varying in &read {
        assert!(written.contains(varying), "{varying:?} in {written:?}");
    }
}

// A gate lights its bars as a static grate does: the fill's share on every
// direct term, the march's own shadow and occlusion leaving as it takes over.
#[test]
fn a_mover_cutout_shades_its_fill_by_the_terms_forwards_copy_does() {
    let copy = squashed(&cutout_mover_source(true));
    for pin in [
        "mover_cutout_lit=cutout_lit_share(cutout);",
        "mover_cutout_amount=cutout.amount;",
        "letn=cutout_shading_normal(select(depth.normal,n_bump,depth.hit_top),n_bump,cutout);",
        "letdirect=dynamic_direct.scale*baked.b*mover_cutout_lit;",
        "*mix(depth_visibility,1.0,mover_cutout_amount)*mover_cutout_lit;",
        "*(geometry.w*shadow)*mover_cutout_lit;",
        "blinn_phong(L,view,n,drive.color,spec_exp,spec_int)*attenuation*mover_cutout_lit;",
    ] {
        assert_eq!(copy.matches(pin).count(), 1, "{pin}");
    }
    let forward = squashed(&cutout_forward_source(true));
    for shared in [
        "indirect=indirect*cutout_indirect_ao(\
         surface_depth_indirect_ao(depth,light_terms),cutout,light_terms);",
        "letcutout=cutout_fill(ddx,ddy,ddx_world,ddy_world,mesh_n,V,view_distance);\
         letdepth=surface_depth_resolve(cutout.amount,in.uv,",
    ] {
        assert_eq!(copy.matches(shared).count(), 1, "{shared}");
        assert_eq!(forward.matches(shared).count(), 1, "{shared}");
    }
}

// Premultiplied: the alpha scales what the albedo reflects and nothing else.
#[test]
fn a_glass_movers_highlight_and_glow_ignore_its_alpha() {
    let glass = squashed(&glass_mover_source(true));
    for pin in [
        "base_color.rgb*(s.lighting+dynamic.lit)*base_color.a+emissive+highlight,base_color.a,",
        "base_color.rgb*(s.lighting+dynamic.diffuse)*base_color.a+emissive\
         +dynamic.specular*spec_color,base_color.a,",
    ] {
        assert_eq!(glass.matches(pin).count(), 1, "{pin}");
    }
    // `highlight` holds every specular term, so none reaches the lit sum.
    let source = glass_mover_source(true);
    let accumulate = squashed(wgsl_fn(&source, "accumulate_pixel_direct"));
    assert_eq!(accumulate.matches("total=total+").count(), 1);
    assert!(accumulate.contains("total=total+mover_light_diffuse("));
    assert!(accumulate.contains("else{untinted_total=untinted_total+term;}"));
}

// AC 97: what each new pipeline asks of a device, by its layout, which is what
// a device charges.
#[test]
fn see_through_mover_bindings_stay_within_device_limits() {
    let (vertex, fragment) = (wgpu::ShaderStages::VERTEX, wgpu::ShaderStages::FRAGMENT);
    let clip: Vec<_> = uniform_bind_group_layout_entries()
        .into_iter()
        .chain([instance_bind_group_layout_entry()])
        .collect();
    let depth = [&clip[..], &material_bind_group_layout_entries()].concat();
    // Material diffuse, emissive, specular and normal; its sampler; the camera
    // and material uniforms.
    assert_eq!(stage_counts(&depth, fragment), [4, 1, 2, 0]);
    // The camera and the instances.
    assert_eq!(stage_counts(&depth, vertex), [0, 0, 1, 1]);

    // The cutout colour and glass pipelines take the mover pass's own layout.
    for cube in [true, false] {
        let colour = [
            &depth[..],
            &light_bind_group_layout_entries(cube),
            &sh_volume::mesh_bind_group_layout_entries(),
        ]
        .concat();
        // Material 4 textures, SH 4, shadows 4, or 2 without the cube array.
        // Samplers: material, shadow comparison, SH. Uniforms: camera, material,
        // lights 2, SH 2. Storage: lights 4, SH 3.
        assert_eq!(
            stage_counts(&colour, fragment),
            [if cube { 12 } else { 10 }, 3, 6, 7]
        );
        // SH 5 textures and its sampler; the camera and SH grid; the instances,
        // and the 2 animated-light buffers sprites read through the shared SH
        // layout.
        assert_eq!(stage_counts(&colour, vertex), [5, 1, 2, 3]);
    }
}

// A level with no see-through mover builds nothing; each class builds its own
// group once, with cube-array shadows on and off.
#[test]
fn a_level_builds_only_the_mover_pipelines_its_classes_need() {
    use crate::render::gpu_create::gpu_creation_counts;
    let test = "a_level_builds_only_the_mover_pipelines_its_classes_need";
    let Some(renderer) = crate::render::gpu_test_harness::offscreen_renderer_or_skip(test, 16, 16)
    else {
        return;
    };
    let device = &renderer.device;
    let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries,
        })
    };
    let camera = layout(&uniform_bind_group_layout_entries());
    let material = layout(&material_bind_group_layout_entries());
    let sh = layout(&sh_volume::mesh_bind_group_layout_entries());
    let needs = |cutout, carved_cutout, glass| SeeThroughNeeds {
        cutout,
        carved_cutout,
        glass,
    };
    for cube in [true, false] {
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let pass = KinematicBrushPass::new(
            device,
            crate::render::DEPTH_FORMAT,
            &camera,
            &material,
            &sh,
            cube,
        );
        let pipelines = pass.see_through_pipelines();
        assert_eq!(pipelines.held(), 0);
        for (asked, built) in [
            (needs(false, false, false), 0),
            (needs(true, false, false), 1),
            (needs(true, false, false), 0),
            (needs(true, true, false), 4),
            (needs(false, false, true), 2),
            (needs(true, true, true), 0),
        ] {
            let before = gpu_creation_counts();
            pipelines.prepare_for(device, asked);
            assert_eq!(
                gpu_creation_counts().since(before).pipelines,
                built,
                "cube arrays {cube}: {asked:?}"
            );
        }
        assert_eq!(pipelines.held(), 7);
        let error = pollster::block_on(scope.pop());
        assert!(
            error.is_none(),
            "cube arrays {cube}: the pipelines build: {error:?}"
        );
    }
}
