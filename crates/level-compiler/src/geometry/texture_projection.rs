// Texture projection: texel-space UVs and tangent basis from a brush side's
// Standard or Valve 220 projection, and the engine/Quake axis transforms.
// See: context/lib/build_pipeline.md §Source-format neutrality

use glam::DVec3;

use crate::bake_math;
use crate::map_data::{Face, TextureProjection};
use crate::map_format::MapFormat;

/// Convert engine-space position (Y-up) back to Quake-space (Z-up).
///
/// Inverse of the `quake_to_engine` transform in parse.rs:
///   engine = (-qy, qz, -qx)
///   quake  = (-engine_z, -engine_x, engine_y)
pub(super) fn engine_to_quake(v: DVec3) -> DVec3 {
    DVec3::new(-v.z, -v.x, v.y)
}

/// Convert engine-space normal back to Quake-space normal.
/// Same transform as positions (direction vector, no scale).
fn engine_normal_to_quake(n: DVec3) -> DVec3 {
    engine_to_quake(n)
}

/// Convert a Quake-space direction vector to engine space (Y-up).
///
/// Inverse of `engine_to_quake`:
///   quake  = (qx, qy, qz)  → engine = (-qy, qz, -qx)
fn quake_to_engine_dir(v: DVec3) -> DVec3 {
    DVec3::new(-v.y, v.z, -v.x)
}

/// Compute the tangent vector and bitangent sign for a face from its texture
/// projection. Tangent = UV s-axis projected onto the face plane, renormalized.
/// Bitangent sign = sign of `cross(normal, tangent) . t_axis`.
///
/// Returns `(tangent_f32, bitangent_sign_positive)`.
pub(super) fn compute_tangent_basis(face: &Face) -> ([f32; 3], bool) {
    let normal = face.normal;

    // Get the UV s-axis and t-axis in engine space.
    let (s_axis, t_axis) = uv_axes_engine_space(face);

    // Project s-axis onto face plane: tangent = s - (s . n) * n, then normalize.
    let tangent_raw = s_axis - normal * s_axis.dot(normal);
    let tangent_len = tangent_raw.length();

    let tangent = if tangent_len > 1e-8 {
        tangent_raw / tangent_len
    } else {
        // Degenerate case: s-axis parallel to normal. Pick an arbitrary
        // perpendicular direction.
        let arbitrary = if normal.x.abs() < 0.9 {
            DVec3::X
        } else {
            DVec3::Y
        };
        normal.cross(arbitrary).normalize()
    };

    // Bitangent sign: determines handedness of the tangent-space basis.
    // bitangent = cross(normal, tangent) * sign
    // We want the bitangent to align with the t-axis direction.
    let computed_bitangent = normal.cross(tangent);
    let bitangent_sign = computed_bitangent.dot(t_axis) >= 0.0;

    let tangent_f32 = [tangent.x as f32, tangent.y as f32, tangent.z as f32];
    (tangent_f32, bitangent_sign)
}

/// Compute the UV s-axis (texture U direction) and t-axis (texture V direction)
/// in engine space for a given face's texture projection.
fn uv_axes_engine_space(face: &Face) -> (DVec3, DVec3) {
    match &face.tex_projection {
        TextureProjection::Valve { u_axis, v_axis, .. } => {
            // Valve 220: explicit axes in Quake space, convert to engine space.
            (quake_to_engine_dir(*u_axis), quake_to_engine_dir(*v_axis))
        }
        TextureProjection::Standard { angle, .. } => {
            // Standard: axes derived from face normal (Quake space), then rotated.
            let quake_normal = engine_normal_to_quake(face.normal);
            let (s_quake, t_quake) = standard_uv_axes(quake_normal, *angle);
            (quake_to_engine_dir(s_quake), quake_to_engine_dir(t_quake))
        }
    }
}

/// Compute the Standard-projection UV axes in Quake space before scale/offset.
///
/// Mirrors the axis selection in `standard_texel_uv` but returns direction
/// vectors instead of scalar projections, incorporating the texture rotation.
fn standard_uv_axes(quake_normal: DVec3, angle: f64) -> (DVec3, DVec3) {
    let du = quake_normal.z.abs();
    let dr = quake_normal.y.abs();
    let df = quake_normal.x.abs();

    // Base axes from closest axis to face normal (same as standard_texel_uv).
    let (base_s, base_t) = if du >= dr && du >= df {
        // Most upward/downward: XY plane → s = +X, t = -Y
        (DVec3::X, DVec3::NEG_Y)
    } else if dr >= du && dr >= df {
        // Most left/right: XZ plane → s = +X, t = -Z
        (DVec3::X, DVec3::NEG_Z)
    } else {
        // Most forward/backward: YZ plane → s = +Y, t = -Z
        (DVec3::Y, DVec3::NEG_Z)
    };

    // Apply texture rotation
    let rot_rad = angle.to_radians();
    let cos_r = bake_math::cos(rot_rad);
    let sin_r = bake_math::sin(rot_rad);

    let s = base_s * cos_r - base_t * sin_r;
    let t = base_s * sin_r + base_t * cos_r;

    (s, t)
}

/// Texel-space UV of an engine-space point on a brush side with outward
/// `normal` and `projection`: the derivation static world and mover faces
/// use, for surfaces built outside geometry extraction.
pub fn brush_side_texel_uv(
    engine_pos: DVec3,
    normal: DVec3,
    projection: &TextureProjection,
) -> [f32; 2] {
    let inverse_scale: f64 = 1.0 / MapFormat::IdTech2.units_to_meters();
    let (u, v) = compute_texel_uv(
        engine_to_quake(engine_pos) * inverse_scale,
        normal,
        projection,
    );
    [u as f32, v as f32]
}

/// Compute un-normalized texel-space UV for a vertex in Quake space.
///
/// Returns (u, v) in texel units. The engine normalizes by dividing by
/// texture width/height at load time.
pub(super) fn compute_texel_uv(
    quake_pos: DVec3,
    normal: DVec3,
    projection: &TextureProjection,
) -> (f64, f64) {
    match projection {
        TextureProjection::Standard {
            u_offset,
            v_offset,
            angle,
            scale_u,
            scale_v,
        } => {
            let quake_normal = engine_normal_to_quake(normal);
            standard_texel_uv(
                quake_pos,
                quake_normal,
                *u_offset,
                *v_offset,
                *angle,
                *scale_u,
                *scale_v,
            )
        }
        TextureProjection::Valve {
            u_axis,
            u_offset,
            v_axis,
            v_offset,
            scale_u,
            scale_v,
        } => valve_texel_uv(
            quake_pos, *u_axis, *u_offset, *v_axis, *v_offset, *scale_u, *scale_v,
        ),
    }
}

/// Standard (idTech2) texel-space UV: project onto closest axis plane,
/// apply rotation, then scale and offset.
///
/// Mirrors shambler's `standard_uv` but omits the texture-size division,
/// producing texel-space coordinates instead of normalized UVs.
fn standard_texel_uv(
    vertex: DVec3,
    quake_normal: DVec3,
    u_offset: f64,
    v_offset: f64,
    angle: f64,
    scale_u: f64,
    scale_v: f64,
) -> (f64, f64) {
    // Choose projection axes from closest axis to face normal (Quake convention).
    let du = quake_normal.z.abs(); // up axis (Z in Quake)
    let dr = quake_normal.y.abs(); // right axis (Y in Quake)
    let df = quake_normal.x.abs(); // forward axis (X in Quake)

    let (x, y) = if du >= dr && du >= df {
        // Face is most upward/downward: project onto XY plane
        (vertex.x, -vertex.y)
    } else if dr >= du && dr >= df {
        // Face is most left/right: project onto XZ plane
        (vertex.x, -vertex.z)
    } else {
        // Face is most forward/backward: project onto YZ plane
        (vertex.y, -vertex.z)
    };

    // Apply texture rotation
    let rot_rad = angle.to_radians();
    let cos_r = bake_math::cos(rot_rad);
    let sin_r = bake_math::sin(rot_rad);
    let rx = x * cos_r - y * sin_r;
    let ry = x * sin_r + y * cos_r;

    // Scale then offset (texel space — no texture-size division).
    let u = rx / scale_u + u_offset;
    let v = ry / scale_v + v_offset;

    (u, v)
}

/// Valve 220 texel-space UV: explicit projection axes with per-axis offset.
///
/// Mirrors shambler's `valve_uv` but omits the texture-size division.
fn valve_texel_uv(
    vertex: DVec3,
    u_axis: DVec3,
    u_offset: f64,
    v_axis: DVec3,
    v_offset: f64,
    scale_u: f64,
    scale_v: f64,
) -> (f64, f64) {
    let u = u_axis.dot(vertex) / scale_u + u_offset;
    let v = v_axis.dot(vertex) / scale_v + v_offset;
    (u, v)
}
