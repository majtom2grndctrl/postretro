// Skinned-mesh material shading: the model's slots, read before the light
// loop, its selected-static specular, and the glow and highlight composition.
// See: context/lib/rendering_pipeline.md §9

// Composed after `skinned_mesh.wgsl` and `material_shading.wgsl`, whose
// helpers it calls by name. Every slot reads through the model's sampler at
// the mesh UV (`sample_post_retro` in `skinned_mesh.wgsl`). Models never run
// Surface Depth: the specular slot's G is never read.

// What a fragment's material says, read ahead of the light loop: no texture
// is sampled inside it or after it.
struct SkinnedMaterial {
    // The shading normal every lit term reads: the normal map through the
    // TBN, or exactly the vertex normal where the slot binds the 1×1 neutral
    // placeholder.
    n: vec3<f32>,
    // Where a highlight's geometry is evaluated: the albedo texel centre
    // (pixel style) or the fragment (smooth style).
    spec_point: SpecularPoint,
    spec: SpecularTexel,
    // The glow: emissive texel times the material's strength; zero without.
    emissive: vec3<f32>,
};

// Pixel or smooth specular style, from group 0 (forward's flag bit).
const SKINNED_SPEC_STYLE_SMOOTH: u32 = 4u;

// Read every material slot. `mesh_n` is the normalized vertex normal; the
// derivatives come from the caller's uniform control flow.
fn skinned_material(
    in: VertexOutput,
    mesh_n: vec3<f32>,
    ddx: vec2<f32>,
    ddy: vec2<f32>,
    ddx_world: vec3<f32>,
    ddy_world: vec3<f32>,
) -> SkinnedMaterial {
    var n = mesh_n;
    // The neutral placeholder decodes a hair off +Z; a model without `_n`
    // keeps its vertex normal to the bit. Authored normals are never 1×1.
    if any(textureDimensions(normal_texture, 0) > vec2<u32>(1u)) {
        let n_ts = sample_normal(normal_texture, in.uv, ddx, ddy);
        n = reconstruct_tbn_normal(mesh_n, in.world_tangent, in.bitangent_sign, n_ts);
    }

    let spec = specular_texel(
        sample_post_retro(spec_texture, aniso_sampler, in.uv, ddx, ddy),
        max(material.shininess, 1.0),
    );
    let smooth_style = (camera.spec_shadowmask_flags & SKINNED_SPEC_STYLE_SMOOTH) != 0u;
    let per_pixel = SpecularPoint(
        in.world_position,
        normalize(camera.camera_position - in.world_position),
    );
    let spec_point = specular_texel_point(
        smooth_style,
        per_pixel,
        in.uv,
        in.uv,
        in.world_position,
        camera.camera_position,
        vec2<f32>(textureDimensions(base_texture, 0)),
        ddx,
        ddy,
        ddx_world,
        ddy_world,
    );

    var emissive = vec3<f32>(0.0);
    if material.emissive_strength > 0.0 {
        emissive = sample_post_retro(emissive_texture, aniso_sampler, in.uv, ddx, ddy).rgb
            * material.emissive_strength;
    }
    if material.emissive_flicker != 0u {
        // Match the pulse sampled by LightComponent::for_projectile. A small
        // UV wave moves the hottest patch without changing the shared pulse.
        let cycle = fract(camera.time) * 6.2831853;
        let pulse = 0.55 + 0.33 * sin(3.0 * cycle) + 0.12 * sin(7.0 * cycle + 0.8);
        let detail = 0.94 + 0.06 * sin(11.0 * cycle + 18.0 * in.uv.x - 12.0 * in.uv.y);
        emissive *= pulse * detail;
    }
    return SkinnedMaterial(n, spec_point, spec, emissive);
}

// One selected-static record's highlight, the mover rule: direction,
// falloff, range and cone from the material's point, gated on the shading
// normal facing the light there, times this fragment's own pool `shadow`. The
// record colour carries the promotion weight, so the highlight fades with it.
fn skinned_light_specular(light: GpuLight, shadow: f32, m: SkinnedMaterial) -> vec3<f32> {
    let position = m.spec_point.position;
    let light_type = bitcast<u32>(light.position_and_type.w);
    var L = -light.direction_and_range.xyz;
    var attenuation = 1.0;
    if light_type <= 1u {
        let to_light = light.position_and_type.xyz - position;
        let dist = length(to_light);
        L = to_light / max(dist, 0.0001);
        attenuation = light_eval_falloff(
            dist,
            light.direction_and_range.w,
            bitcast<u32>(light.color_and_falloff_model.w),
        );
        if light_type == 1u {
            attenuation = attenuation * light_eval_cone_attenuation(
                L,
                light.direction_and_range.xyz,
                light.cone_angles_and_pad.x,
                light.cone_angles_and_pad.y,
            );
        }
    }
    if !(dot(m.n, L) > 0.0) {
        return vec3<f32>(0.0);
    }
    return blinn_phong(
        L,
        m.spec_point.view,
        m.n,
        light.color_and_falloff_model.xyz,
        m.spec.exponent,
        m.spec.intensity,
    ) * (attenuation * shadow);
}

// The light loop's sums: diffuse irradiance, and the selected-static
// highlight before its colour.
struct SkinnedDirect {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
};

// A fragment's colour, and the same colour with its highlight left out (the
// glossy floor layer's highlight-free target).
struct SkinnedShaded {
    colour: vec4<f32>,
    highlight_free: vec4<f32>,
};

// Albedo times light, plus glow, plus the highlight in the albedo or the
// texel's tint colour. Without a highlight or glow each adds an exact zero.
fn skinned_compose(
    base_color: vec4<f32>,
    lighting: vec3<f32>,
    specular: vec3<f32>,
    m: SkinnedMaterial,
) -> SkinnedShaded {
    let spec_color = select(
        base_color.rgb,
        specular_tint(base_color.rgb, m.spec.tint),
        m.spec.tinted,
    );
    let unhighlighted = base_color.rgb * lighting + m.emissive;
    return SkinnedShaded(
        vec4<f32>(unhighlighted + specular * spec_color, base_color.a),
        vec4<f32>(unhighlighted, base_color.a),
    );
}
