// Per-vertex tangent frames for model normal mapping, in the world's convention.
// See: context/lib/resource_management.md §4.3, §7

//! The engine's tangent frame, shared with brush faces: T runs along
//! increasing U, B = cross(N, T) × sign runs along increasing V (image down,
//! UV origin top-left). One `_n.png` therefore gives one relief on a brush
//! and on a model.
//!
//! glTF's `TANGENT` keeps T but defines B = cross(N, T) × w along the normal
//! map's +Y, which glTF draws image-up. Its B is the engine's B reversed, so
//! the engine sign is −w.

use glam::Vec3;

/// Squared length below which an accumulated tangent is degenerate.
const DEGENERATE_LENGTH_SQUARED: f32 = 1.0e-12;
/// UV-area determinant below which a triangle contributes no direction.
const DEGENERATE_UV_AREA: f32 = 1.0e-12;

/// An authored glTF `TANGENT` in the engine convention: same direction, sign
/// −w.
pub(crate) fn engine_tangent_from_gltf(tangent: [f32; 4]) -> [f32; 4] {
    [tangent[0], tangent[1], tangent[2], -tangent[3]]
}

/// Derive one tangent per vertex, `[x, y, z, sign]`, from the triangle list
/// `indices` (local to these vertices), `positions`, `normals` and `uvs`.
///
/// Each triangle adds its ∂P/∂u and ∂P/∂v to its corners; a corner's T is the
/// summed ∂P/∂u made perpendicular to its normal, and its sign puts
/// cross(N, T) × sign on the summed ∂P/∂v's side. A vertex no triangle with UV
/// area reaches gets a unit vector perpendicular to its normal and sign +1,
/// never an error.
pub(crate) fn derive_tangents(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Vec<[f32; 4]> {
    let count = positions.len();
    let mut along_u = vec![Vec3::ZERO; count];
    let mut along_v = vec![Vec3::ZERO; count];
    for &[a, b, c] in indices.as_chunks::<3>().0 {
        let [a, b, c] = [a as usize, b as usize, c as usize];
        if a >= count || b >= count || c >= count {
            continue;
        }
        let edge_1 = Vec3::from(positions[b]) - Vec3::from(positions[a]);
        let edge_2 = Vec3::from(positions[c]) - Vec3::from(positions[a]);
        let (du_1, dv_1) = (uvs[b][0] - uvs[a][0], uvs[b][1] - uvs[a][1]);
        let (du_2, dv_2) = (uvs[c][0] - uvs[a][0], uvs[c][1] - uvs[a][1]);
        let determinant = du_1 * dv_2 - du_2 * dv_1;
        if !determinant.is_finite() || determinant.abs() < DEGENERATE_UV_AREA {
            continue;
        }
        let inverse = 1.0 / determinant;
        let d_du = (edge_1 * dv_2 - edge_2 * dv_1) * inverse;
        let d_dv = (edge_2 * du_1 - edge_1 * du_2) * inverse;
        if !d_du.is_finite() || !d_dv.is_finite() {
            continue;
        }
        for corner in [a, b, c] {
            along_u[corner] += d_du;
            along_v[corner] += d_dv;
        }
    }

    (0..count)
        .map(|vertex| {
            let normal = Vec3::from(normals[vertex]).normalize_or_zero();
            let projected = along_u[vertex] - normal * normal.dot(along_u[vertex]);
            if !projected.is_finite() || projected.length_squared() < DEGENERATE_LENGTH_SQUARED {
                let fallback = perpendicular_unit(normal);
                return [fallback.x, fallback.y, fallback.z, 1.0];
            }
            let tangent = projected.normalize();
            let sign = if normal.cross(tangent).dot(along_v[vertex]) >= 0.0 {
                1.0
            } else {
                -1.0
            };
            [tangent.x, tangent.y, tangent.z, sign]
        })
        .collect()
}

/// A unit vector perpendicular to `normal`, chosen as the world bake chooses
/// one for a face whose texture axis runs along its normal.
fn perpendicular_unit(normal: Vec3) -> Vec3 {
    let arbitrary = if normal.x.abs() < 0.9 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let perpendicular = normal.cross(arbitrary);
    if perpendicular.length_squared() < DEGENERATE_LENGTH_SQUARED {
        // A zero normal: any unit vector packs.
        Vec3::X
    } else {
        perpendicular.normalize()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shader's TBN: a tangent-space normal into world space.
    fn relief(normal: [f32; 3], tangent: [f32; 4], n_ts: Vec3) -> Vec3 {
        let n = Vec3::from(normal);
        let t = Vec3::new(tangent[0], tangent[1], tangent[2]);
        let t = (t - n * t.dot(n)).normalize();
        let b = n.cross(t) * tangent[3];
        (t * n_ts.x + b * n_ts.y + n * n_ts.z).normalize()
    }

    fn assert_close(a: Vec3, b: Vec3, what: &str) {
        assert!((a - b).length() < 1.0e-5, "{what}: {a:?} vs {b:?}");
    }

    /// A unit quad in the XY plane facing +Z, its image drawn upright: U runs
    /// along +X, V (image down) along −Y.
    type Mesh = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>);

    fn upright_quad() -> Mesh {
        (
            vec![
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
            ],
            vec![[0.0, 0.0, 1.0]; 4],
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            vec![0, 3, 2, 0, 2, 1],
        )
    }

    #[test]
    fn tangent_derived_on_an_upright_quad_follows_u_and_puts_b_along_v() {
        let (positions, normals, uvs, indices) = upright_quad();
        for tangent in derive_tangents(&positions, &normals, &uvs, &indices) {
            assert_close(
                Vec3::new(tangent[0], tangent[1], tangent[2]),
                Vec3::X,
                "T = +U",
            );
            let b = Vec3::Z.cross(Vec3::X) * tangent[3];
            assert_close(b, Vec3::NEG_Y, "B runs along increasing V, image down");
        }
    }

    /// Two triangles mirrored across U at a split seam, as a symmetric unwrap
    /// exports them. Each half's T follows its own +U, so the halves carry
    /// opposite tangents and opposite signs, and a map's U relief mirrors
    /// while its V relief stays.
    #[test]
    fn tangent_derived_on_a_mirrored_uv_pair_flips_t_and_sign_per_half() {
        let positions = vec![
            // Left half: U grows with +X.
            [-1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
            // Right half: the seam vertices split, U grows with −X.
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 0.0, 0.0],
        ];
        let normals = vec![[0.0, 0.0, 1.0]; 6];
        let uvs = vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [1.0, 0.0],
            [0.0, 0.0],
            [1.0, 1.0],
        ];
        let tangents = derive_tangents(&positions, &normals, &uvs, &[0, 2, 1, 3, 5, 4]);
        let n_ts = Vec3::new(0.3, 0.4, 0.866).normalize();
        for (vertex, tangent) in tangents.iter().enumerate() {
            let left = vertex < 3;
            let t = Vec3::new(tangent[0], tangent[1], tangent[2]);
            assert_close(t, if left { Vec3::X } else { Vec3::NEG_X }, "T");
            assert_eq!(tangent[3], if left { -1.0 } else { 1.0 }, "sign");
            let world = relief(normals[vertex], *tangent, n_ts);
            let x = if left { n_ts.x } else { -n_ts.x };
            assert_close(world, Vec3::new(x, -n_ts.y, n_ts.z), "relief");
        }
    }

    /// One map, one relief: a tangent authored in glTF's convention (B =
    /// cross(N, T) × w along the map's image-up +Y) and the derived one shade
    /// the same perturbed normal once converted.
    #[test]
    fn tangent_authored_in_gltf_convention_agrees_with_derived_relief() {
        let (positions, normals, uvs, indices) = upright_quad();
        let derived = derive_tangents(&positions, &normals, &uvs, &indices);
        // Image-up on this quad is +Y = cross(+Z, +X), so an exporter writes
        // w = +1.
        let authored = engine_tangent_from_gltf([1.0, 0.0, 0.0, 1.0]);
        for n_ts in [
            Vec3::new(0.3, 0.4, 0.866),
            Vec3::new(-0.5, 0.1, 0.86),
            Vec3::new(0.0, -0.6, 0.8),
        ] {
            let n_ts = n_ts.normalize();
            for (vertex, tangent) in derived.iter().enumerate() {
                assert_close(
                    relief(normals[vertex], authored, n_ts),
                    relief(normals[vertex], *tangent, n_ts),
                    "authored and derived relief",
                );
            }
        }
        assert_eq!(engine_tangent_from_gltf([0.0, 1.0, 0.0, -1.0])[3], 1.0);
    }

    #[test]
    fn tangent_falls_back_perpendicular_on_zero_uv_area() {
        let (positions, _, _, indices) = upright_quad();
        let normal = Vec3::new(0.0, 0.6, 0.8);
        let normals = vec![normal.to_array(); 4];
        // Every corner at one UV: no triangle has area to derive from.
        let uvs = vec![[0.5, 0.5]; 4];
        for tangent in derive_tangents(&positions, &normals, &uvs, &indices) {
            let t = Vec3::new(tangent[0], tangent[1], tangent[2]);
            assert!(t.is_finite());
            assert!((t.length() - 1.0).abs() < 1.0e-5, "unit");
            assert!(t.dot(normal).abs() < 1.0e-5, "perpendicular to N");
            assert_eq!(tangent[3], 1.0);
        }
    }

    #[test]
    fn tangent_derivation_tolerates_out_of_range_indices_and_unreached_vertices() {
        let positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [5.0; 3]];
        let normals = vec![[0.0, 0.0, 1.0]; 4];
        let uvs = vec![[0.0, 1.0], [1.0, 1.0], [0.0, 0.0], [0.0, 0.0]];
        let tangents = derive_tangents(&positions, &normals, &uvs, &[0, 1, 2, 0, 1, 9]);
        assert_eq!(tangents.len(), 4);
        assert_close(
            Vec3::new(tangents[0][0], tangents[0][1], tangents[0][2]),
            Vec3::X,
            "T",
        );
        // Vertex 3 belongs to no triangle.
        assert_eq!(tangents[3][3], 1.0);
        assert!(Vec3::new(tangents[3][0], tangents[3][1], tangents[3][2]).is_normalized());
    }
}
