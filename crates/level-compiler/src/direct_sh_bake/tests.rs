// Tests for the direct SH bakes (ids 35, 41): reach cull, determinism, cache and encode.
// See: context/lib/build_pipeline.md §Build Cache

use super::*;
use crate::bvh_build::build_bvh;
use crate::delta_sh_cache::DeltaShCacheTally;
use crate::geometry::{FaceIndexRange, GeometryResult};
use crate::light_namespaces::{AlphaLightsNs, AnimatedBakedLights, StaticBakedLights};
use crate::map_data::{FalloffModel, LightAnimation, LightType, ShadowType};
use crate::partition::{Aabb as CompilerAabb, BspChild, BspLeaf, BspNode, BspTree};
use crate::portals::Portal;
use glam::DVec3;
use postretro_level_format::delta_sh_volumes::{
    DELTA_TILE_TEXEL_F16_COUNT, PROBES_PER_CELL as FORMAT_PROBES_PER_CELL,
};
use postretro_level_format::direct_sh_delta_volumes::DirectShDeltaVolumesSection;
use postretro_level_format::entity_shadow_lights::EntityShadowLightsSection;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
use postretro_level_format::octahedral::irradiance_interior_texel_direction;
use postretro_level_format::octahedral::irradiance_tile_origin;
use postretro_level_format::texture_names::TextureNamesSection;
use std::collections::HashSet;

fn tri_vertex(pos: [f32; 3]) -> Vertex {
    Vertex::new(
        pos,
        [0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        true,
        [0.0, 0.0],
        0,
    )
}

fn multi_triangle_geometry(triangles: &[[[f32; 3]; 3]]) -> GeometryResult {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut faces = Vec::new();
    let mut face_index_ranges = Vec::new();
    for (i, tri) in triangles.iter().enumerate() {
        let base = (i * 3) as u32;
        for &p in tri {
            vertices.push(tri_vertex(p));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2]);
        faces.push(FaceMeta {
            leaf_index: 0,
            texture_index: 0,
        });
        face_index_ranges.push(FaceIndexRange {
            index_offset: base,
            index_count: 3,
        });
    }
    GeometryResult {
        geometry: GeometrySection {
            vertices,
            indices,
            faces,
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges,
        face_ids: Vec::new(),
    }
}

/// Open-topped box (floor + three walls) spanning ~4 m → a 5×4×5 probe grid at
/// 1 m spacing, enough work for rayon to schedule across several threads.
fn floor_and_walls_geometry() -> GeometryResult {
    let floor_a = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 0.0, 4.0]];
    let floor_b = [[0.0, 0.0, 0.0], [4.0, 0.0, 4.0], [0.0, 0.0, 4.0]];
    let wall_near = [[0.0, 0.0, 0.0], [0.0, 0.0, 4.0], [0.0, 3.0, 0.0]];
    let wall_far = [[4.0, 0.0, 0.0], [4.0, 0.0, 4.0], [4.0, 3.0, 0.0]];
    let wall_side = [[0.0, 0.0, 4.0], [4.0, 0.0, 4.0], [0.0, 3.0, 4.0]];
    multi_triangle_geometry(&[floor_a, floor_b, wall_near, wall_far, wall_side])
}

/// A long floor strip spanning `len` m along x (3 m wide along z). At 1 m
/// spacing the grid is `(len+1)×1×4`, so affinity cells (4 probes each) cleanly
/// separate distant x-regions — coarse cells don't straddle a mid-strip split.
fn long_floor_geometry(len: f32) -> GeometryResult {
    let floor_a = [[0.0, 0.0, 0.0], [len, 0.0, 0.0], [len, 0.0, 3.0]];
    let floor_b = [[0.0, 0.0, 0.0], [len, 0.0, 3.0], [0.0, 0.0, 3.0]];
    multi_triangle_geometry(&[floor_a, floor_b])
}

fn tree_all_empty() -> BspTree {
    BspTree {
        nodes: Vec::new(),
        leaves: vec![BspLeaf {
            face_indices: Vec::new(),
            bounds: CompilerAabb {
                min: DVec3::splat(-1000.0),
                max: DVec3::splat(1000.0),
            },
            is_solid: false,
            defining_planes: Vec::new(),
        }],
    }
}

fn static_point_light(origin: DVec3, range: f32, color: [f32; 3]) -> MapLight {
    MapLight {
        origin,
        carrier: String::new(),
        light_type: LightType::Point,
        intensity: 2.0,
        color,
        falloff_model: FalloffModel::Linear,
        falloff_range: range,
        light_size: 0.0,
        angular_diameter: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        animation: None,
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: vec![],
        shadow_type: ShadowType::StaticLightMap,
        area: None,
    }
}

fn static_spot_light(
    origin: DVec3,
    range: f32,
    direction: [f32; 3],
    outer_degrees: f32,
) -> MapLight {
    let mut light = static_point_light(origin, range, [1.0, 0.8, 0.6]);
    light.light_type = LightType::Spot;
    light.cone_angle_inner = Some((outer_degrees * 0.5).to_radians());
    light.cone_angle_outer = Some(outer_degrees.to_radians());
    light.cone_direction = Some(direction);
    light
}

fn bake_single_selected_spot(
    light: MapLight,
    reach_policy: AffinityReachPolicy,
) -> DirectShDeltaVolumesSection {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![light];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let alpha_lights = AlphaLightsNs::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let selected = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let progress = crate::reporter::StageProgress::indeterminate();
    let control = BakeControl::new(
        std::sync::Arc::new(crate::governor::Governor::new(2, false)),
        &progress,
    );

    bake_direct_sh_delta_volumes_with_reach_policy(
        &inputs,
        &ShConfig { probe_spacing: 0.5 },
        &alpha_lights,
        &selected,
        None,
        &control,
        reach_policy,
    )
    .0
    .expect("selected spotlight must retain at least its canonical entry")
    .0
}

/// Decode an RGBA16F atlas blob back into f16-bit RGBA texels.
fn decode_atlas(section: &DirectShVolumeSection) -> Vec<[u16; 4]> {
    section
        .atlas
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| {
            [
                u16::from_le_bytes([c[0], c[1]]),
                u16::from_le_bytes([c[2], c[3]]),
                u16::from_le_bytes([c[4], c[5]]),
                u16::from_le_bytes([c[6], c[7]]),
            ]
        })
        .collect()
}

fn decode_atlas_f32(section: &DirectShVolumeSection) -> Vec<[f32; 4]> {
    decode_atlas(section)
        .into_iter()
        .map(|rgba| {
            [
                f16_to_f32(rgba[0]),
                f16_to_f32(rgba[1]),
                f16_to_f32(rgba[2]),
                f16_to_f32(rgba[3]),
            ]
        })
        .collect()
}

/// Decode f16 bits → f32 (finite non-negative magnitudes; the irradiance
/// atlas is always non-negative).
fn f16_to_f32(bits: u16) -> f32 {
    crate::sh_bake::f16_bits_to_f32(bits)
}

/// Reconstruct direct irradiance at a probe for a receiver normal `n` by
/// sampling the nearest interior octahedral texel whose direction is closest
/// to `n`. Returns the per-channel f32 irradiance.
fn reconstruct_irradiance(
    section: &DirectShVolumeSection,
    atlas: &[[u16; 4]],
    probe_index: usize,
    n: glam::Vec3,
) -> glam::Vec3 {
    let origin = irradiance_tile_origin(
        probe_index,
        section.tile_dimension,
        section.atlas_tiles_per_row,
    );
    let interior = section.tile_dimension - 2 * section.tile_border;
    let aw = section.atlas_dimensions[0] as usize;
    let mut best_dot = f32::NEG_INFINITY;
    let mut best = glam::Vec3::ZERO;
    for iy in 0..interior {
        for ix in 0..interior {
            let dir = glam::Vec3::from(irradiance_interior_texel_direction(
                ix,
                iy,
                section.tile_dimension,
                section.tile_border,
            ));
            let d = dir.dot(n);
            if d > best_dot {
                best_dot = d;
                let ax = origin[0] + section.tile_border + ix;
                let ay = origin[1] + section.tile_border + iy;
                let texel = atlas[ay as usize * aw + ax as usize];
                best = glam::Vec3::new(
                    f16_to_f32(texel[0]),
                    f16_to_f32(texel[1]),
                    f16_to_f32(texel[2]),
                );
            }
        }
    }
    best
}

fn flat_index(x: usize, y: usize, z: usize, dims: [u32; 3]) -> usize {
    z * dims[0] as usize * dims[1] as usize + y * dims[0] as usize + x
}

fn bake_direct_for_lights(lights: &[MapLight], geo: &GeometryResult) -> DirectShVolumeSection {
    let (bvh, prims, _) = build_bvh(geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let static_lights = StaticBakedLights::from_lights(lights);
    let animated_lights = AnimatedBakedLights::from_lights(lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    bake_direct_sh_volume(&inputs, &ShConfig { probe_spacing: 1.0 })
}

fn accumulate_delta_atlas(
    base: &DirectShVolumeSection,
    delta: &DirectShDeltaVolumesSection,
) -> Vec<[f32; 4]> {
    let texel_count = base.atlas_dimensions[0] as usize * base.atlas_dimensions[1] as usize;
    let mut atlas = vec![[0.0f32; 4]; texel_count];
    let affinity_x = delta.affinity_dims[0];
    let affinity_y = delta.affinity_dims[1];
    let tile_dim = delta.tile_dimension as usize;
    let probe_stride = tile_dim * tile_dim * DELTA_TILE_TEXEL_F16_COUNT;
    let subblock_stride = FORMAT_PROBES_PER_CELL * probe_stride;
    let mut entry_index = 0usize;

    for cell in 0..delta.affinity_cell_count() {
        let cell_x = cell as u32 % affinity_x;
        let cell_y = (cell as u32 / affinity_x) % affinity_y;
        let cell_z = cell as u32 / (affinity_x * affinity_y);
        for _ in delta.affinity_offsets[cell]..delta.affinity_offsets[cell + 1] {
            let subblock_base = entry_index * subblock_stride;
            for local_z in 0..AFFINITY_FACTOR {
                for local_y in 0..AFFINITY_FACTOR {
                    for local_x in 0..AFFINITY_FACTOR {
                        let px = cell_x * AFFINITY_FACTOR + local_x;
                        let py = cell_y * AFFINITY_FACTOR + local_y;
                        let pz = cell_z * AFFINITY_FACTOR + local_z;
                        let local_probe = (local_x
                            + local_y * AFFINITY_FACTOR
                            + local_z * AFFINITY_FACTOR * AFFINITY_FACTOR)
                            as usize;
                        if px >= base.grid_dimensions[0]
                            || py >= base.grid_dimensions[1]
                            || pz >= base.grid_dimensions[2]
                        {
                            continue;
                        }
                        let probe_index =
                            flat_index(px as usize, py as usize, pz as usize, base.grid_dimensions);
                        let origin = irradiance_tile_origin(
                            probe_index,
                            base.tile_dimension,
                            base.atlas_tiles_per_row,
                        );
                        let probe_base = subblock_base + local_probe * probe_stride;
                        for tile_y in 0..tile_dim {
                            for tile_x in 0..tile_dim {
                                let src = probe_base
                                    + (tile_y * tile_dim + tile_x) * DELTA_TILE_TEXEL_F16_COUNT;
                                let dst_x = origin[0] as usize + tile_x;
                                let dst_y = origin[1] as usize + tile_y;
                                let dst = dst_y * base.atlas_dimensions[0] as usize + dst_x;
                                for (channel, out) in atlas[dst][..3].iter_mut().enumerate() {
                                    *out += f16_to_f32(delta.delta_subblocks[src + channel]);
                                }
                            }
                        }
                    }
                }
            }
            entry_index += 1;
        }
    }

    atlas
}

#[test]
fn controlled_direct_sh_reports_every_probe_and_is_deterministic() {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![
        static_point_light(DVec3::new(0.5, 1.0, 0.5), 8.0, [1.0, 0.5, 0.25]),
        static_point_light(DVec3::new(3.0, 2.0, 3.0), 8.0, [0.25, 0.5, 1.0]),
    ];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };

    let progress = crate::reporter::StageProgress::indeterminate();
    let control = BakeControl::new(
        std::sync::Arc::new(crate::governor::Governor::new(2, false)),
        &progress,
    );
    let a = bake_direct_sh_volume_controlled(&inputs, &config, &control).to_bytes();
    assert_eq!(progress.total(), Some(progress.completed()));
    assert!(progress.completed() > 0);
    let b = bake_direct_sh_volume(&inputs, &config).to_bytes();
    assert_eq!(
        a, b,
        "direct SH bake output drifted between runs; the build-stage cache requires \
         byte-identical output for identical inputs",
    );
}

/// Portal/falloff regression: culling drops a provably-zero light while
/// preserving byte-identical output.
///
/// The two bakes share the SAME compact geometry and the SAME two-leaf BSP
/// split at x=2. They differ ONLY in the portal list: the unculled reference
/// adds a portal connecting the two leaves (so the reach flood keeps every
/// cell and every light is considered at every probe), while the culled bake
/// has no portals (leaf-1-only lights drop from leaf-0 cells). The bytes must
/// still match because every culled light contributes exactly zero where it
/// was dropped: the far out-of-range light is zero by falloff everywhere, and
/// the +x leaf-1 light's short falloff range does not reach any leaf-0 probe,
/// so even when the unculled reference considers it there it adds zero. A far
/// out-of-range light is culled to zero cells by the falloff AABB, giving
/// `culled_count > 0`.
///
/// Leaning byte-equality on falloff (rather than occlusion) keeps the
/// provably-zero guarantee robust against grazing rays around a finite wall,
/// while still exercising the portal reach path through
/// `decompose_affinity_for_lights`.
#[test]
fn direct_sh_culled_equals_unculled_and_culls_at_least_one_light() {
    // A 16 m floor strip → a 17×1×4 grid, affinity cells 5×1×1 (4 probes per
    // x-cell). The split at x=12 sits on the cx=3 boundary, so the coarse
    // cells separate the two leaves cleanly (no straddling cell entangles
    // leaf-0 and leaf-1 probes).
    let geo = long_floor_geometry(16.0);
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let exterior: HashSet<usize> = HashSet::new();

    // A reaching light near x=2, a far out-of-range light (its clamped AABB
    // covers far fewer than all cells → dropped cells), and a +x (leaf 1)
    // light at x=14 whose short range (1.5) never reaches any leaf-0 probe —
    // dropped from leaf-0 cells by portal reachability in the culled bake, and
    // contributing zero there by falloff in the unculled reference.
    let lights = vec![
        static_point_light(DVec3::new(2.0, 1.5, 1.5), 8.0, [1.0, 0.8, 0.6]),
        static_point_light(DVec3::new(500.0, 500.0, 500.0), 2.0, [1.0, 1.0, 1.0]),
        static_point_light(DVec3::new(14.0, 1.5, 1.5), 1.5, [0.5, 0.5, 1.0]),
    ];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);

    // Shared BSP split at x=12: back (x<12) = leaf 0, front (x>12) = leaf 1.
    let tree = BspTree {
        nodes: vec![BspNode {
            plane_normal: DVec3::X,
            plane_distance: 12.0,
            front: BspChild::Leaf(1),
            back: BspChild::Leaf(0),
            parent: None,
        }],
        leaves: vec![
            BspLeaf {
                face_indices: Vec::new(),
                bounds: CompilerAabb {
                    min: DVec3::splat(-1000.0),
                    max: DVec3::splat(1000.0),
                },
                is_solid: false,
                defining_planes: Vec::new(),
            },
            BspLeaf {
                face_indices: Vec::new(),
                bounds: CompilerAabb {
                    min: DVec3::splat(-1000.0),
                    max: DVec3::splat(1000.0),
                },
                is_solid: false,
                defining_planes: Vec::new(),
            },
        ],
    };
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let config = ShConfig { probe_spacing: 1.0 };

    // Culled bake: NO portals → leaf-1-only lights drop from leaf-0 cells.
    let inputs_culled = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    // Unculled reference: a portal connects the two leaves → the reach flood
    // keeps every cell, so every light is considered at every probe. The
    // portal polygon is irrelevant to the cull (only the leaf pair matters).
    let portals = vec![Portal {
        polygon: Vec::new(),
        front_leaf: 0,
        back_leaf: 1,
    }];
    let inputs_unculled = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &portals,
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };

    let culled_count = log_cull_savings(&inputs_culled, &config);
    assert!(
        culled_count > 0,
        "portal/falloff regression requires a provably-zero light to be culled",
    );

    let culled = bake_direct_sh_volume(&inputs_culled, &config).to_bytes();
    let unculled = bake_direct_sh_volume(&inputs_unculled, &config).to_bytes();
    assert_eq!(
        culled, unculled,
        "culled vs unculled baked bytes must be equal — a culled light is \
         provably zero-contribution at the probes it was dropped from",
    );
}

/// AC 2: a shadowed probe bakes strictly less direct irradiance than a lit
/// probe. A solid wall between a light and one probe occludes its direct term.
#[test]
fn direct_sh_shadowed_probe_is_dimmer_than_lit_probe() {
    // Floor plus a solid vertical wall at x=2 spanning the box, so a light on
    // the -x side directly lights probes there but is occluded for +x probes.
    let floor_a = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 0.0, 4.0]];
    let floor_b = [[0.0, 0.0, 0.0], [4.0, 0.0, 4.0], [0.0, 0.0, 4.0]];
    // Tall wall at x=2 (two triangles), blocking the light from the +x side.
    let wall_a = [[2.0, 0.0, 0.0], [2.0, 0.0, 4.0], [2.0, 3.0, 0.0]];
    let wall_b = [[2.0, 3.0, 0.0], [2.0, 0.0, 4.0], [2.0, 3.0, 4.0]];
    let geo = multi_triangle_geometry(&[floor_a, floor_b, wall_a, wall_b]);
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();

    // Light on the -x side, high enough to be above the floor but the wall
    // shadows the +x side. Large range so falloff doesn't confound the test.
    let lights = vec![static_point_light(
        DVec3::new(0.5, 2.0, 2.0),
        50.0,
        [1.0, 1.0, 1.0],
    )];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };
    let section = bake_direct_sh_volume(&inputs, &config);
    let atlas = decode_atlas(&section);
    let dims = section.grid_dimensions;

    // Lit probe: -x side, near the light. Shadowed probe: +x side, behind the
    // wall. Both one step off the floor (y=1) so neither is invalid.
    let lit = flat_index(1, 1, 2, dims);
    let shadowed = flat_index(3, 1, 2, dims);
    assert_eq!(section.tile_dimension, TILE_DIMENSION);

    // Mid-cone receiver normal — never the exact lobe axis.
    // Point the normal generally toward the light (-x, +y) for both.
    let n = glam::Vec3::new(-0.6, 0.8, 0.0).normalize();
    let lit_irr = reconstruct_irradiance(&section, &atlas, lit, n);
    let shadowed_irr = reconstruct_irradiance(&section, &atlas, shadowed, n);

    assert!(
        lit_irr.length() > 0.0,
        "lit probe must receive direct light, got {lit_irr}",
    );
    assert!(
        shadowed_irr.length() < lit_irr.length(),
        "shadowed probe ({shadowed_irr}) must be dimmer than lit probe ({lit_irr})",
    );
}

/// AC 7 support: the static-direct filter excludes animated and dynamic
/// lights (and `Sdf`-typed lights, whose direct term is runtime-traced).
#[test]
fn static_direct_filter_excludes_animated_dynamic_and_sdf() {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();

    // 0: static StaticLightMap (kept). 1: animated (excluded by StaticBakedLights).
    // 2: dynamic (excluded by StaticBakedLights). 3: Sdf static (excluded by
    // the direct shadow-type filter — runtime-traced direct).
    let mut animated = static_point_light(DVec3::new(1.0, 1.0, 1.0), 8.0, [1.0; 3]);
    animated.animation = Some(LightAnimation {
        period: 1.0,
        phase: 0.0,
        brightness: Some(vec![0.0, 1.0]),
        color: None,
        direction: None,
        start_active: true,
    });
    let mut dynamic = static_point_light(DVec3::new(2.0, 1.0, 2.0), 8.0, [1.0; 3]);
    dynamic.is_dynamic = true;
    let mut sdf = static_point_light(DVec3::new(3.0, 1.0, 3.0), 8.0, [1.0; 3]);
    sdf.shadow_type = ShadowType::Sdf;

    let lights = vec![
        static_point_light(DVec3::new(0.5, 1.0, 0.5), 8.0, [1.0; 3]),
        animated,
        dynamic,
        sdf,
    ];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let static_refs = static_light_refs(&sh_ctx);

    // StaticBakedLights already drops animated (1) and dynamic (2): refs = [0, 3].
    assert_eq!(
        static_refs.len(),
        2,
        "StaticBakedLights must drop animated + dynamic"
    );

    // The direct filter then drops the Sdf light, leaving only light 0, and its
    // global index must remain its position in the static_lights slice (0).
    let (direct_lights, global_indices) = static_direct_lights(&static_refs);
    assert_eq!(
        direct_lights.len(),
        1,
        "direct filter must drop the Sdf light"
    );
    assert_eq!(
        global_indices,
        vec![0],
        "kept light keeps its global static index"
    );
}

fn bake_direct_sh_delta_selection_index_fixture() -> (
    DirectShDeltaVolumesSection,
    DirectDeltaBakeStats,
    Option<usize>,
    usize,
) {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![
        static_point_light(DVec3::new(0.5, 1.0, 0.5), 50.0, [1.0, 0.7, 0.4]),
        static_point_light(DVec3::new(2.0, 1.0, 2.0), 50.0, [0.2, 0.2, 0.2]),
        static_point_light(DVec3::new(3.5, 1.0, 3.5), 50.0, [0.4, 0.7, 1.0]),
    ];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let alpha_lights = AlphaLightsNs::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let selected = EntityShadowLightsSection {
        light_indices: vec![0, 2],
    };

    let progress = crate::reporter::StageProgress::indeterminate();
    let control = BakeControl::new(
        std::sync::Arc::new(crate::governor::Governor::new(2, false)),
        &progress,
    );
    let (delta, stats) = bake_direct_sh_delta_volumes_controlled(
        &inputs,
        &ShConfig { probe_spacing: 1.0 },
        &alpha_lights,
        &selected,
        None,
        &control,
    )
    .expect("selected lights should produce direct deltas");
    (delta, stats, progress.total(), progress.completed())
}

#[test]
fn direct_sh_delta_affinity_lights_are_selection_indices() {
    let (delta, _, total, completed) = bake_direct_sh_delta_selection_index_fixture();
    assert_eq!(total, Some(delta.affinity_lights.len()));
    assert_eq!(completed, delta.affinity_lights.len());

    assert!(
        delta.affinity_lights.iter().all(|&index| index < 2),
        "affinity_lights must store selection indices, not AlphaLights indices: {:?}",
        delta.affinity_lights,
    );
    assert!(
        delta.affinity_lights.contains(&1),
        "the second selected light must be encoded as selection index 1"
    );
    assert!(
        !delta.affinity_lights.contains(&2),
        "AlphaLights index 2 must not appear in affinity_lights"
    );
}

#[test]
fn cone_culled_direct_delta_matches_post_drop_cube_reach_bytes() {
    let light = static_spot_light(DVec3::new(2.0, 2.5, 2.0), 10.0, [0.0, -1.0, 0.0], 12.0);
    let cube = bake_single_selected_spot(light.clone(), AffinityReachPolicy::INDIRECT);
    let cone = bake_single_selected_spot(light, AffinityReachPolicy::SELECTED_DIRECT);

    assert!(
        cone.affinity_lights.len() < cube.affinity_lights.len(),
        "the fixture must exercise at least one outside-cone cell"
    );
    let (cube_dropped, _) = crate::delta_drop_policy::drop_direct_zero_entries(&cube);
    let (cone_dropped, _) = crate::delta_drop_policy::drop_direct_zero_entries(&cone);
    assert_eq!(cone_dropped.to_bytes(), cube_dropped.to_bytes());
}

#[test]
fn fully_cone_culled_direct_delta_keeps_drop_policies_canonical_cell() {
    let light = static_spot_light(DVec3::new(2.0, 10.0, 2.0), 20.0, [0.0, 1.0, 0.0], 5.0);
    let cube = bake_single_selected_spot(light.clone(), AffinityReachPolicy::INDIRECT);
    let cone = bake_single_selected_spot(light, AffinityReachPolicy::SELECTED_DIRECT);
    let (cube_dropped, _) = crate::delta_drop_policy::drop_direct_zero_entries(&cube);
    let (cone_dropped, _) = crate::delta_drop_policy::drop_direct_zero_entries(&cone);

    assert_eq!(cone.affinity_lights.len(), 1);
    assert_eq!(cone_dropped.affinity_lights.len(), 1);
    assert_eq!(cone_dropped.to_bytes(), cube_dropped.to_bytes());
}

#[test]
fn directional_direct_delta_is_byte_identical_to_cube_reach() {
    let mut light = static_point_light(DVec3::new(2.0, 2.5, 2.0), 10.0, [1.0, 0.8, 0.6]);
    light.light_type = LightType::Directional;
    light.cone_direction = Some([0.0, -1.0, 0.0]);

    let cube = bake_single_selected_spot(light.clone(), AffinityReachPolicy::INDIRECT);
    let direct = bake_single_selected_spot(light, AffinityReachPolicy::SELECTED_DIRECT);

    assert_eq!(direct.to_bytes(), cube.to_bytes());
}

#[test]
fn direct_sh_delta_all_culled_publishes_zero_progress() {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    // The far source lands in leaf 1, while every affinity-cell centroid for
    // this compact geometry lands in leaf 0. With no portal, the production
    // reach flood rejects every AABB-clamped candidate cell.
    let tree = BspTree {
        nodes: vec![BspNode {
            plane_normal: DVec3::X,
            plane_distance: 100.0,
            front: BspChild::Leaf(1),
            back: BspChild::Leaf(0),
            parent: None,
        }],
        leaves: vec![
            BspLeaf {
                face_indices: Vec::new(),
                bounds: CompilerAabb {
                    min: DVec3::splat(-1000.0),
                    max: DVec3::splat(1000.0),
                },
                is_solid: false,
                defining_planes: Vec::new(),
            },
            BspLeaf {
                face_indices: Vec::new(),
                bounds: CompilerAabb {
                    min: DVec3::splat(-1000.0),
                    max: DVec3::splat(1000.0),
                },
                is_solid: false,
                defining_planes: Vec::new(),
            },
        ],
    };
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![static_point_light(
        DVec3::splat(500.0),
        1.0,
        [1.0, 0.7, 0.4],
    )];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let alpha_lights = AlphaLightsNs::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let selected = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let progress = crate::reporter::StageProgress::indeterminate();
    let control = BakeControl::new(
        std::sync::Arc::new(crate::governor::Governor::new(2, false)),
        &progress,
    );

    let (section, tally) = bake_direct_sh_delta_volumes_controlled_with_tally(
        &inputs,
        &ShConfig { probe_spacing: 1.0 },
        &alpha_lights,
        &selected,
        None,
        &control,
    );

    assert!(
        section.is_none(),
        "all-culled selected lights omit direct deltas"
    );
    assert_eq!(progress.total(), Some(0));
    assert_eq!(progress.completed(), 0);
    assert_eq!(tally, DeltaShCacheTally::default());
}

#[test]
fn direct_sh_delta_stats_total_matches_section_payload() {
    let (delta, stats, _, _) = bake_direct_sh_delta_selection_index_fixture();
    let selected_static_indices = [0u64, 2];
    let bytes_per_csr_entry =
        delta.delta_subblocks.len() * std::mem::size_of::<u16>() / delta.affinity_lights.len();
    let mut expected_rows: Vec<_> = selected_static_indices
        .iter()
        .enumerate()
        .filter_map(|(selection_slot, &static_index)| {
            let csr_entry_count = delta
                .affinity_lights
                .iter()
                .filter(|&&slot| slot as usize == selection_slot)
                .count();
            (csr_entry_count != 0).then_some((
                selection_slot,
                static_index,
                csr_entry_count,
                csr_entry_count * bytes_per_csr_entry,
            ))
        })
        .collect();
    expected_rows
        .sort_unstable_by(|left, right| right.3.cmp(&left.3).then_with(|| left.0.cmp(&right.0)));

    assert_eq!(
        stats.rows.len(),
        expected_rows.len(),
        "histogram must contain one row for every selected slot with CSR entries"
    );
    for (row, &(selection_slot, static_index, csr_entry_count, byte_total)) in
        stats.rows.iter().zip(&expected_rows)
    {
        assert_eq!(row.selection_slot, selection_slot);
        assert_eq!(row.static_index, static_index);
        assert_eq!(row.csr_entry_count, csr_entry_count);
        assert_eq!(row.byte_total, byte_total);
    }
    assert!(
        stats.rows.windows(2).all(|pair| {
            pair[0].byte_total > pair[1].byte_total
                || (pair[0].byte_total == pair[1].byte_total
                    && pair[0].selection_slot < pair[1].selection_slot)
        }),
        "histogram rows must be descending by payload bytes, then selection slot"
    );
    assert_eq!(
        stats.total_bytes,
        delta.delta_subblocks.len() * std::mem::size_of::<u16>(),
        "histogram total must account for every serialized f16 half"
    );
    assert_eq!(
        stats.rows.iter().map(|row| row.byte_total).sum::<usize>(),
        stats.total_bytes,
        "per-selection-slot histogram rows must sum to the total"
    );
}

#[test]
fn direct_sh_delta_subtraction_matches_bake_excluding_selected_light() {
    const DELTA_SUBTRACTION_EPSILON: f32 = 0.02;

    let geo = floor_and_walls_geometry();
    let selected_light = static_point_light(DVec3::new(0.5, 1.0, 0.5), 50.0, [0.2, 0.12, 0.06]);
    let kept_light = static_point_light(DVec3::new(3.5, 2.0, 3.5), 50.0, [0.06, 0.12, 0.2]);
    let lights = vec![selected_light.clone(), kept_light.clone()];

    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let alpha_lights = AlphaLightsNs::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };

    let base = bake_direct_sh_volume(&inputs, &config);
    let selected = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let (delta, _) =
        bake_direct_sh_delta_volumes(&inputs, &config, &alpha_lights, &selected).unwrap();
    let excluded = bake_direct_for_lights(&[kept_light], &geo);

    assert_eq!(base.grid_dimensions, excluded.grid_dimensions);
    let base_atlas = decode_atlas_f32(&base);
    let delta_atlas = accumulate_delta_atlas(&base, &delta);
    let excluded_atlas = decode_atlas_f32(&excluded);

    let mut max_error = 0.0f32;
    for ((base_texel, delta_texel), excluded_texel) in base_atlas
        .iter()
        .zip(delta_atlas.iter())
        .zip(excluded_atlas.iter())
    {
        for channel in 0..3 {
            let composed = (base_texel[channel] - delta_texel[channel]).max(0.0);
            let error = (composed - excluded_texel[channel]).abs();
            max_error = max_error.max(error);
        }
    }

    assert!(
        max_error <= DELTA_SUBTRACTION_EPSILON,
        "base - selected direct delta must match a bake excluding selected lights; \
         max_error={max_error}, tolerance={DELTA_SUBTRACTION_EPSILON}",
    );
}

/// Empty geometry yields the empty-section degradation path.
#[test]
fn empty_geometry_returns_empty_direct_section() {
    let geo = GeometryResult {
        geometry: GeometrySection {
            vertices: Vec::new(),
            indices: Vec::new(),
            faces: Vec::new(),
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: Vec::new(),
        face_ids: Vec::new(),
    };
    let bvh = bvh::bvh::Bvh { nodes: Vec::new() };
    let prims: Vec<crate::bvh_build::BvhPrimitive> = Vec::new();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights: &[MapLight] = &[];
    let static_lights = StaticBakedLights::from_lights(lights);
    let animated_lights = AnimatedBakedLights::from_lights(lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: 0,
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let section = bake_direct_sh_volume(&inputs, &ShConfig { probe_spacing: 1.0 });
    assert_eq!(section.grid_dimensions, [0, 0, 0]);
    assert_eq!(section.atlas_dimensions, [0, 0]);
    assert_eq!(section.layer_count, 0);
    assert_eq!(section.tiles_per_layer, 0);
    assert!(section.atlas.is_empty());
}

/// AC 13: the production emit produces a BC6H-tagged section whose atlas blob
/// is the padded 4×4-block payload, while the logical tile geometry is
/// unchanged. Decoding the blocks back reproduces the bake's irradiance within
/// the BC6H round-trip tolerance.
#[test]
fn encode_direct_section_bc6h_tags_and_pads_to_block_size() {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![static_point_light(
        DVec3::new(2.0, 1.5, 2.0),
        8.0,
        [1.0, 0.8, 0.6],
    )];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };

    let raw = bake_direct_sh_volume(&inputs, &config);
    assert_eq!(raw.irradiance_format, IRRADIANCE_FORMAT_RGBA16F);

    let encoded = encode_direct_section_bc6h(&raw, false);
    assert_eq!(encoded.irradiance_format, IRRADIANCE_FORMAT_BC6H);
    // Logical tile geometry is unchanged — only the encoded buffer is padded.
    assert_eq!(encoded.grid_dimensions, raw.grid_dimensions);
    assert_eq!(encoded.atlas_dimensions, raw.atlas_dimensions);
    assert_eq!(encoded.atlas_tiles_per_row, raw.atlas_tiles_per_row);

    // Blob length equals the padded 4×4-block payload size.
    let padded_w = raw.atlas_dimensions[0].div_ceil(4) * 4;
    let padded_h = raw.atlas_dimensions[1].div_ceil(4) * 4;
    let expected_len =
        raw.layer_count as usize * (padded_w / 4) as usize * (padded_h / 4) as usize * 16;
    assert_eq!(encoded.atlas.len(), expected_len);

    // The encoded section round-trips through the format codec.
    let restored = DirectShVolumeSection::from_bytes(&encoded.to_bytes()).unwrap();
    assert_eq!(restored, encoded);
}

/// The debug bypass returns the RGBA16F section verbatim (A/B + determinism
/// baseline), and the pre-compression dense figure is defined either way.
#[test]
fn encode_direct_section_bc6h_debug_bypass_is_passthrough() {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![static_point_light(
        DVec3::new(2.0, 1.5, 2.0),
        8.0,
        [1.0, 0.8, 0.6],
    )];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };

    let raw = bake_direct_sh_volume(&inputs, &config);
    let bypassed = encode_direct_section_bc6h(&raw, true);
    assert_eq!(
        bypassed, raw,
        "debug bypass must return the RGBA16F section as-is"
    );

    // Pre-compression dense figure is the padded RGBA-f32 buffer size.
    let padded_w = raw.atlas_dimensions[0].div_ceil(4) * 4;
    let padded_h = raw.atlas_dimensions[1].div_ceil(4) * 4;
    assert_eq!(
        direct_dense_atlas_byte_size(&raw),
        raw.layer_count as usize * padded_w as usize * padded_h as usize * 16,
    );
}

#[test]
fn encode_direct_section_bc6h_concatenates_layer_blocks_in_order() {
    let grid = [20, 1, 1];
    let atlas_layout =
        postretro_level_format::octahedral::irradiance_atlas_array_layout(grid, 6, 20).unwrap();
    assert!(atlas_layout.layer_count > 1);
    let atlas_dimensions = [atlas_layout.atlas_width, atlas_layout.atlas_height];
    let layer_bytes = atlas_dimensions[0] as usize * atlas_dimensions[1] as usize * 8;
    let raw = DirectShVolumeSection {
        grid_origin: [0.0, 0.0, 0.0],
        cell_size: [1.0, 1.0, 1.0],
        grid_dimensions: grid,
        tile_dimension: 6,
        tile_border: 1,
        atlas_dimensions,
        layer_count: atlas_layout.layer_count,
        tiles_per_layer: atlas_layout.tiles_per_layer,
        atlas_tiles_per_row: atlas_layout.atlas_tiles_per_row,
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        atlas: vec![0; atlas_layout.layer_count as usize * layer_bytes],
    };

    let encoded = encode_direct_section_bc6h(&raw, false);
    let (padded_w, padded_h) = bc6h_padded_atlas_dimensions(raw.atlas_dimensions);
    let encoded_layer_len = (padded_w / 4) as usize * (padded_h / 4) as usize * 16;
    assert_eq!(
        encoded.atlas.len(),
        raw.layer_count as usize * encoded_layer_len
    );
    assert_eq!(encoded.layer_count, raw.layer_count);
    assert_eq!(encoded.tiles_per_layer, raw.tiles_per_layer);
    DirectShVolumeSection::from_bytes(&encoded.to_bytes()).unwrap();
}

/// An empty section (no probe grid) passes through the encoder untouched —
/// there is nothing to compress.
#[test]
fn encode_direct_section_bc6h_empty_section_passthrough() {
    let empty = empty_section();
    let encoded = encode_direct_section_bc6h(&empty, false);
    assert_eq!(encoded, empty);
    assert_eq!(direct_dense_atlas_byte_size(&empty), 0);
}

/// Build the padded *physical* RGBA-f32 atlas the BC6H emitter/uploader feeds
/// the GPU: each axis padded up to a multiple of 4 (`bc6h_padded_atlas_dimensions`),
/// tiles at the SAME texel positions as the logical atlas, fringe zeroed. This
/// mirrors `encode_direct_section_bc6h`'s decode-into-padded-buffer step (without
/// the lossy BC6H block round-trip, so the comparison isolates the layout/UV
/// bug rather than codec error). Returns `(rgba_f32, padded_w, padded_h)`.
fn build_padded_physical_atlas(section: &DirectShVolumeSection) -> (Vec<f32>, u32, u32) {
    let aw = section.atlas_dimensions[0];
    let ah = section.atlas_dimensions[1];
    let (padded_w, padded_h) = bc6h_padded_atlas_dimensions(section.atlas_dimensions);
    let mut rgba = vec![0.0f32; padded_w as usize * padded_h as usize * 4];
    for y in 0..ah {
        for x in 0..aw {
            let src = ((y * aw + x) * 8) as usize;
            let dst = ((y * padded_w + x) * 4) as usize;
            for c in 0..4 {
                let bits = u16::from_le_bytes([
                    section.atlas[src + c * 2],
                    section.atlas[src + c * 2 + 1],
                ]);
                rgba[dst + c] = f16_to_f32(bits);
            }
        }
    }
    (rgba, padded_w, padded_h)
}

/// Model the WGSL sampler's UV math (`sh_sample.wgsl::sample_probe_atlas_tex`)
/// for an interior texel direction, reading the padded physical buffer the GPU
/// actually samples. `divisor` is the atlas extent used to normalize the UV:
/// the SHADER FIX passes the buffer's PHYSICAL dims (`textureDimensions`); the
/// BUG passed the LOGICAL `atlas_dimensions`.
///
/// For an interior texel center, `oct_encode(dir) * interior == interior_xy + 0.5`,
/// so the shader's continuous `texel` coordinate lands exactly on the center of
/// atlas pixel `(origin + border + interior_xy)`. A bilinear tap at an exact
/// texel center returns that texel, so we recover the sampled texel by
/// `floor(uv * physical_dims)` — the integer pixel the center UV resolves to.
fn sample_padded_like_shader(
    section: &DirectShVolumeSection,
    rgba: &[f32],
    padded_w: u32,
    padded_h: u32,
    probe_index: usize,
    n: glam::Vec3,
) -> glam::Vec3 {
    let origin = irradiance_tile_origin(
        probe_index,
        section.tile_dimension,
        section.atlas_tiles_per_row,
    );
    let interior = section.tile_dimension - 2 * section.tile_border;
    // Pick the interior texel whose direction best matches `n` (same selection
    // the logical-layout `reconstruct_irradiance` uses, so the two reads target
    // the same tile texel — only the divisor under test differs).
    let mut best_dot = f32::NEG_INFINITY;
    let mut best_ix = 0u32;
    let mut best_iy = 0u32;
    for iy in 0..interior {
        for ix in 0..interior {
            let dir = glam::Vec3::from(irradiance_interior_texel_direction(
                ix,
                iy,
                section.tile_dimension,
                section.tile_border,
            ));
            let d = dir.dot(n);
            if d > best_dot {
                best_dot = d;
                best_ix = ix;
                best_iy = iy;
            }
        }
    }

    // Shader's continuous texel-center coordinate for that interior texel.
    let texel_x = origin[0] as f32 + section.tile_border as f32 + best_ix as f32 + 0.5;
    let texel_y = origin[1] as f32 + section.tile_border as f32 + best_iy as f32 + 0.5;

    // Normalize by the divisor under test, then resolve to the physical pixel
    // the center UV lands on (matching the GPU's bilinear-at-center behavior).
    let uv = glam::Vec2::new(texel_x / padded_w as f32, texel_y / padded_h as f32);
    let px = (uv.x * padded_w as f32).floor() as i64;
    let py = (uv.y * padded_h as f32).floor() as i64;
    let px = px.clamp(0, padded_w as i64 - 1) as usize;
    let py = py.clamp(0, padded_h as i64 - 1) as usize;
    let off = (py * padded_w as usize + px) * 4;
    glam::Vec3::new(rgba[off], rgba[off + 1], rgba[off + 2])
}

/// Same as `sample_padded_like_shader` but normalizes the UV by the LOGICAL
/// `atlas_dimensions` (the BUG) while still reading the PHYSICAL buffer — the
/// exact mismatch the shader fix removed. Returns the texel that the stretched
/// UV resolves to in the padded buffer.
fn sample_padded_with_logical_divisor(
    section: &DirectShVolumeSection,
    rgba: &[f32],
    padded_w: u32,
    padded_h: u32,
    probe_index: usize,
    n: glam::Vec3,
) -> glam::Vec3 {
    let origin = irradiance_tile_origin(
        probe_index,
        section.tile_dimension,
        section.atlas_tiles_per_row,
    );
    let interior = section.tile_dimension - 2 * section.tile_border;
    let mut best_dot = f32::NEG_INFINITY;
    let mut best_ix = 0u32;
    let mut best_iy = 0u32;
    for iy in 0..interior {
        for ix in 0..interior {
            let dir = glam::Vec3::from(irradiance_interior_texel_direction(
                ix,
                iy,
                section.tile_dimension,
                section.tile_border,
            ));
            let d = dir.dot(n);
            if d > best_dot {
                best_dot = d;
                best_ix = ix;
                best_iy = iy;
            }
        }
    }
    let texel_x = origin[0] as f32 + section.tile_border as f32 + best_ix as f32 + 0.5;
    let texel_y = origin[1] as f32 + section.tile_border as f32 + best_iy as f32 + 0.5;
    let aw = section.atlas_dimensions[0] as f32;
    let ah = section.atlas_dimensions[1] as f32;
    // BUG: divide by logical, sample physical → progressive stretch.
    let uv = glam::Vec2::new(texel_x / aw, texel_y / ah);
    let px = ((uv.x * padded_w as f32).floor() as i64).clamp(0, padded_w as i64 - 1) as usize;
    let py = ((uv.y * padded_h as f32).floor() as i64).clamp(0, padded_h as i64 - 1) as usize;
    let off = (py * padded_w as usize + px) * 4;
    glam::Vec3::new(rgba[off], rgba[off + 1], rgba[off + 2])
}

/// Regression (lighting--entity-direct-sh): the direct BC6H atlas is uploaded at
/// a 4-padded PHYSICAL extent, but the shared sampler normalized the UV by the
/// LOGICAL `sh_grid.atlas_dimensions` (multiples of tile-dim 6, almost never
/// 4-aligned). That divides the texel coordinate by the wrong extent, so a
/// logical texel `t` was sampled at physical `t·(padded/logical)` — a progressive
/// stretch that pulled the zeroed fringe into the tap and broke brightness parity
/// (AC 1). The fix normalizes by the atlas's OWN physical extent
/// (`textureDimensions`).
///
/// This test models the shader's UV math on the as-uploaded padded physical
/// buffer: reading it with the SAMPLER's physical-extent normalization recovers
/// the same irradiance as the logical-layout reconstruction, AND the
/// logical-divisor read (the bug) DIVERGES — pinning the regression.
#[test]
fn direct_sh_padded_physical_sample_matches_logical_reconstruction() {
    // A 16 m floor strip, whose grid gives a logical atlas axis that is NOT
    // 4-aligned, so the BC6H emitter pads it and the physical extent strictly
    // exceeds the logical — the precondition that triggered the stretch
    // (asserted below).
    let geo = long_floor_geometry(16.0);
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![static_point_light(
        DVec3::new(8.0, 2.0, 1.5),
        50.0,
        [1.0, 0.8, 0.6],
    )];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };

    let section = bake_direct_sh_volume(&inputs, &config);
    let logical_atlas = decode_atlas(&section);

    // Precondition: the padded physical extent must exceed the logical extent on
    // at least one axis, or there is no stretch to catch.
    let (padded_w, padded_h) = bc6h_padded_atlas_dimensions(section.atlas_dimensions);
    assert!(
        padded_w > section.atlas_dimensions[0] || padded_h > section.atlas_dimensions[1],
        "test scene must produce a non-4-aligned logical atlas so the physical \
         padding differs (logical {:?}, padded {padded_w}x{padded_h})",
        section.atlas_dimensions,
    );

    let (padded_rgba, pw, ph) = build_padded_physical_atlas(&section);
    assert_eq!((pw, ph), (padded_w, padded_h));

    // A lit probe with a HIGH linear index (large x), so its tile sits far from
    // the atlas origin where the progressive stretch is largest — the buggy
    // logical-divisor read lands on a different physical pixel there. Light is
    // overhead at x=8, z=1.5; pick the valid probe nearest a point just
    // above the floor under it.
    let layout = probe_grid_layout(&sh_ctx, &config);
    let under_light = DVec3::new(8.0, 0.25, 1.5);
    let probe = (0..layout.total_probes())
        .filter(|&p| layout.validity[p] != 0)
        .min_by(|&a, &b| {
            let d = |p: usize| layout.probe_positions[p].distance(under_light);
            d(a).total_cmp(&d(b))
        })
        .expect("a valid probe");

    // Mid-cone receiver normal (~20°-45° off the probe→light axis) — NOT the
    // exact lobe peak, which carries ~6.25% intrinsic L2 overshoot. The light
    // is overhead (+y) and slightly +z of the probe.
    let n = glam::Vec3::new(0.0, 0.85, 0.5).normalize();

    let logical = reconstruct_irradiance(&section, &logical_atlas, probe, n);
    assert!(
        logical.length() > 1.0e-3,
        "lit probe must carry direct irradiance for the comparison to be meaningful, got {logical}",
    );

    // The FIX: physical-extent normalization recovers the logical-layout value.
    let physical = sample_padded_like_shader(&section, &padded_rgba, pw, ph, probe, n);
    let eps = 1.0e-4_f32;
    assert!(
        (physical - logical).length() <= eps,
        "physical-divisor sample {physical} of the padded buffer must match the \
         logical-layout reconstruction {logical} within {eps} (the shader fix)",
    );

    // The BUG: logical-divisor normalization of the padded buffer DIVERGES. This
    // pins the regression — if someone reintroduced `sh_grid.atlas_dimensions` as
    // the direct divisor, this assertion would fail.
    let bugged = sample_padded_with_logical_divisor(&section, &padded_rgba, pw, ph, probe, n);
    assert!(
        (bugged - logical).length() > eps,
        "logical-divisor sample {bugged} of the padded buffer must DIVERGE from the \
         correct reconstruction {logical} (the stretch the fix removed)",
    );
}

/// AC 10: mutating a keyed input (here, `probe_spacing`) changes the
/// `DirectCacheKey`, causing a cache miss and producing a different bake.
#[test]
fn direct_sh_cache_key_changes_when_keyed_input_mutates() {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![static_point_light(
        DVec3::new(2.0, 1.5, 2.0),
        8.0,
        [1.0, 0.8, 0.6],
    )];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };

    let config_a = ShConfig { probe_spacing: 1.0 };
    let config_b = ShConfig { probe_spacing: 0.5 };

    // Compute keys for both configs; they must differ.
    let static_refs = static_light_refs(&sh_ctx);
    let (direct_lights, global_indices) = static_direct_lights(&static_refs);
    let geom_hash = geometry_content_hash(inputs.sh_ctx.geometry);

    let layout_a = probe_grid_layout(inputs.sh_ctx, &config_a);
    let key_a = direct_cache_key(
        &inputs,
        &layout_a,
        &direct_lights,
        &global_indices,
        config_a.probe_spacing,
        &geom_hash,
        crate::ray_traversal::TRACER_EPOCH,
    );

    let layout_b = probe_grid_layout(inputs.sh_ctx, &config_b);
    let key_b = direct_cache_key(
        &inputs,
        &layout_b,
        &direct_lights,
        &global_indices,
        config_b.probe_spacing,
        &geom_hash,
        crate::ray_traversal::TRACER_EPOCH,
    );

    assert_ne!(
        key_a.as_filename(),
        key_b.as_filename(),
        "mutating probe_spacing must produce a different DirectCacheKey (miss)",
    );

    // Warm the cache with config_a, then bake with config_b using the same
    // cache: it must be a miss (different key) and produce different bytes.
    let dir = std::env::temp_dir().join(format!(
        "postretro_direct_sh_cache_miss_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = StageCache::new(&dir).expect("cache dir");

    let bake_a = bake_direct_sh_volume_cached(&inputs, &config_a, Some(&cache)).to_bytes();
    let bake_b = bake_direct_sh_volume_cached(&inputs, &config_b, Some(&cache)).to_bytes();

    assert_ne!(
        bake_a, bake_b,
        "mutated probe_spacing must produce a different bake result (cache miss path)",
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn direct_sh_volume_key_changes_with_tracer_epoch() {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![static_point_light(
        DVec3::new(2.0, 1.5, 2.0),
        8.0,
        [1.0, 0.8, 0.6],
    )];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };
    let layout = probe_grid_layout(inputs.sh_ctx, &config);
    let static_refs = static_light_refs(&sh_ctx);
    let (direct_lights, global_indices) = static_direct_lights(&static_refs);
    let geom_hash = geometry_content_hash(inputs.sh_ctx.geometry);
    let key = |tracer_epoch| {
        direct_cache_key(
            &inputs,
            &layout,
            &direct_lights,
            &global_indices,
            config.probe_spacing,
            &geom_hash,
            tracer_epoch,
        )
        .as_filename()
    };

    let epoch = crate::ray_traversal::TRACER_EPOCH;
    assert_ne!(key(epoch), key(epoch + 1));
}

/// Cache round-trip: a second build with a warm cache reproduces the first
/// build byte-for-byte, and matches the uncached bake.
#[test]
fn direct_sh_cache_round_trip_matches_uncached() {
    let geo = floor_and_walls_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![static_point_light(
        DVec3::new(2.0, 1.5, 2.0),
        8.0,
        [1.0, 0.8, 0.6],
    )];
    let static_lights = StaticBakedLights::from_lights(&lights);
    let animated_lights = AnimatedBakedLights::from_lights(&lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    };
    let config = ShConfig { probe_spacing: 1.0 };

    let dir = std::env::temp_dir().join(format!(
        "postretro_direct_sh_cache_test_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = StageCache::new(&dir).expect("cache dir");

    let uncached = bake_direct_sh_volume(&inputs, &config).to_bytes();
    let first = bake_direct_sh_volume_cached(&inputs, &config, Some(&cache)).to_bytes();
    let second = bake_direct_sh_volume_cached(&inputs, &config, Some(&cache)).to_bytes();

    assert_eq!(uncached, first, "cached miss must match the uncached bake");
    assert_eq!(first, second, "cached hit must reproduce the first build");

    let _ = std::fs::remove_dir_all(&dir);
}
