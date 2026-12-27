// Tests for the sparse delta SH bake (id 27): CSR shape, sub-block placement and cache reuse.
// See: context/lib/build_pipeline.md §PRL section IDs

use super::*;
use crate::bvh_build::build_bvh;
use crate::geometry::FaceIndexRange;
use crate::map_data::{FalloffModel, LightAnimation, LightType};
use crate::partition::{Aabb as CompilerAabb, BspLeaf, BspTree};
use crate::sh_bake::bounce_sample_index;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::texture_names::TextureNamesSection;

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

/// A 16m cube of world geometry: vertices span [-8, 8] on every axis, so the
/// base grid origin is (-8,-8,-8) and (at 1m spacing) base dims are 17³,
/// affinity dims ceil(17/4) = 5³ = 125 cells.
fn cube_geometry() -> GeometryResult {
    let s = 8.0_f32;
    let corners = [
        [-s, -s, -s],
        [s, -s, -s],
        [s, s, -s],
        [-s, s, -s],
        [-s, -s, s],
        [s, -s, s],
        [s, s, s],
        [-s, s, s],
    ];
    GeometryResult {
        geometry: GeometrySection {
            vertices: corners.iter().map(|&p| tri_vertex(p)).collect(),
            indices: vec![0, 1, 2],
            faces: vec![FaceMeta {
                leaf_index: 0,
                texture_index: 0,
            }],
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: vec![FaceIndexRange {
            index_offset: 0,
            index_count: 3,
        }],
        face_ids: Vec::new(),
        see_through: Vec::new(),
        sky: Default::default(),
    }
}

fn empty_geometry() -> GeometryResult {
    GeometryResult {
        geometry: GeometrySection {
            vertices: Vec::new(),
            indices: Vec::new(),
            faces: Vec::new(),
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: Vec::new(),
        face_ids: Vec::new(),
        see_through: Vec::new(),
        sky: Default::default(),
    }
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

fn animated_point_light(origin: DVec3, range: f32) -> MapLight {
    MapLight {
        origin,
        carrier: String::new(),
        light_type: LightType::Point,
        intensity: 1.0,
        color: [1.0, 1.0, 1.0],
        falloff_model: FalloffModel::Linear,
        falloff_range: range,
        light_size: 0.0,
        angular_diameter: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: None,
        animation: Some(LightAnimation {
            period: 1.0,
            phase: 0.0,
            brightness: Some(vec![0.0, 1.0, 0.0]),
            color: None,
            direction: None,
            start_active: true,
        }),
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: vec![],
        shadow_type: crate::map_data::ShadowType::StaticLightMap,
        area: None,
    }
}

// --- Sub-block layout --------------------------------------------------

#[test]
fn subblock_payload_has_expected_length_and_tile_geometry() {
    let geo = cube_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    // A single light at the origin; its AABB clips to a small cell block.
    let lights = vec![animated_point_light(DVec3::ZERO, 2.0)];
    let envelope = AnimatedBakedLights::from_lights(&lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &envelope,
    };
    let section = bake_delta_sh_volumes(&inputs, &crate::sh_bake::ShConfig { probe_spacing: 1.0 })
        .expect("expected a section");

    // Index-parallel: payload length = entries × 64 × one octahedral tile.
    assert_eq!(
        section.expected_delta_subblock_f16_count(),
        Some(section.delta_subblocks.len()),
        "the dense bake must satisfy the descriptor-driven payload identity"
    );
    assert!(!section.affinity_lights.is_empty());
    assert_eq!(section.tile_dimension, DEFAULT_IRRADIANCE_TILE_DIMENSION);
    assert_eq!(section.tile_border, DEFAULT_IRRADIANCE_TILE_BORDER);
    // NOTE: no "any probe nonzero" assertion here. The delta is
    // INDIRECT-only: with this sparse single-triangle fixture the
    // origin probes have no surfaces to bounce off, so an all-zero payload is
    // correct. The nonzero-tile contract is covered by
    // `subblock_stores_indirect_only_not_direct_plus_indirect` (bit-exact vs
    // the indirect-only reference) instead.
}

/// Delta irradiance is INDIRECT-ONLY. The baked sub-block at a probe must
/// equal the indirect-only bounce tile — NOT direct + indirect. The animated
/// light's direct term lives in `lm_anim`; folding it into the delta too
/// would double-count.
#[test]
fn subblock_stores_indirect_only_not_direct_plus_indirect() {
    // Light on a base-probe position inside cell (1,1,1)'s block, with
    // cube geometry so there is a real bounce to register. Grid probe 5
    // per axis lies inside the cube; cell 1 covers grid probes 4..7, so it
    // is local lx=ly=lz=1 → local = 1 + 1*4 + 1*16 = 21.
    let geo = cube_geometry();
    let lattice = probe_lattice(&geo, 1.0).expect("the cube has geometry");
    let probe = crate::sh_bake::ProbeLatticeCoord(lattice.min_coord().map(|c| c + 5));
    let light_pos = lattice.position_of(probe);
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let mut authored_light = animated_point_light(light_pos, 1.5);
    authored_light.color = [0.25, 0.5, 0.75];
    authored_light.intensity = 3.0;
    let lights = vec![authored_light];
    let envelope = AnimatedBakedLights::from_lights(&lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &envelope,
    };
    let section = bake_delta_sh_volumes(&inputs, &crate::sh_bake::ShConfig { probe_spacing: 1.0 })
        .expect("expected a section");

    // The CSR entry for cell (1,1,1) must exist (the light reaches it).
    let [nx, ny, _] = section.affinity_dims.map(|d| d as usize);
    let cell = 1 + nx + nx * ny;
    assert!(section.affinity_offsets[cell + 1] > section.affinity_offsets[cell]);
    let entry = section.affinity_offsets[cell] as usize;
    let local = 21usize;
    let entry_base = section.affinity_offsets[..cell]
        .windows(2)
        .zip(&section.valid_probe_masks[..cell])
        .map(|(offsets, &mask)| {
            (offsets[1] - offsets[0]) as usize
                * mask.count_ones() as usize
                * DEFAULT_DELTA_PROBE_F16_STRIDE
        })
        .sum::<usize>()
        + (entry - section.affinity_offsets[cell] as usize)
            * section.valid_probe_masks[cell].count_ones() as usize
            * DEFAULT_DELTA_PROBE_F16_STRIDE;
    let within_cell_rank =
        (section.valid_probe_masks[cell] & ((1u64 << local) - 1)).count_ones() as usize;
    let slot = entry_base + within_cell_rank * DEFAULT_DELTA_PROBE_F16_STRIDE;

    // Recompute the reference indirect-only SH at this probe and pack it
    // through the same octahedral tile path the base bake uses, then compare
    // bit-for-bit.
    let ctx = RaytracingCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
    };
    let pos = light_pos.as_vec3();
    let mut unit_light = lights[0].clone();
    unit_light.color = [1.0; 3];
    unit_light.intensity = 1.0;
    let indirect = bake_probe_indirect_rgb(
        &ctx,
        pos,
        &unit_light,
        light_seed_axis(&unit_light),
        (cell * PROBES_PER_CELL + local) as u64,
        BounceVisibility::OneSample,
    );
    let expected_tile = pack_octahedral_irradiance_tile(
        &indirect,
        true,
        DEFAULT_IRRADIANCE_TILE_DIMENSION,
        DEFAULT_IRRADIANCE_TILE_BORDER,
    );
    let expected: Vec<u16> = expected_tile
        .iter()
        .flat_map(|texel| texel.rgba[..DELTA_TILE_TEXEL_F16_COUNT].iter().copied())
        .collect();
    let stored = &section.delta_subblocks[slot..slot + DEFAULT_DELTA_PROBE_F16_STRIDE];
    assert_eq!(
        stored,
        &expected[..],
        "delta sub-block must store unit-radiance indirect transport, not authored radiance or direct light",
    );
}

/// A hard animated light traces its one hard ray under either bounce mode,
/// so its delta sub-blocks are byte-identical one-sample and full-set.
#[test]
fn hard_light_delta_subblocks_match_full_set_bit_identically() {
    let geo = cube_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![animated_point_light(DVec3::new(-7.0, -7.0, -7.0), 1.5)];
    assert_eq!(lights[0].light_size, 0.0, "fixture light must be hard");
    let envelope = AnimatedBakedLights::from_lights(&lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &envelope,
    };
    let config = crate::sh_bake::ShConfig { probe_spacing: 1.0 };
    let bake = |visibility| {
        bake_delta_sh_volumes_with_visibility(
            &inputs,
            &inputs.own_flood(&config),
            &config,
            None,
            &BakeControl::unrestricted(),
            visibility,
        )
        .0
        .expect("expected a section")
    };
    let one = bake(BounceVisibility::OneSample);
    let full = bake(BounceVisibility::FullSet(
        &crate::texel_footprint::NO_EMBEDDED_EMITTERS,
    ));
    assert!(
        one.delta_subblocks.iter().any(|&h| h != 0),
        "the fixture must bake a nonzero bounce"
    );
    assert_eq!(one.to_bytes(), full.to_bytes());
}

/// Floor at y = 0 with a half-plane occluder at y = 2.5 over +X: a soft
/// light overhead throws a penumbra across the floor the probes bounce off.
fn occluded_floor_geometry() -> GeometryResult {
    let triangles: [[[f32; 3]; 3]; 4] = [
        [[-8.0, 0.0, -8.0], [8.0, 0.0, -8.0], [8.0, 0.0, 8.0]],
        [[-8.0, 0.0, -8.0], [8.0, 0.0, 8.0], [-8.0, 0.0, 8.0]],
        [[0.0, 2.5, -4.0], [4.0, 2.5, -4.0], [4.0, 2.5, 4.0]],
        [[0.0, 2.5, -4.0], [4.0, 2.5, 4.0], [0.0, 2.5, 4.0]],
    ];
    GeometryResult {
        geometry: GeometrySection {
            vertices: triangles.iter().flatten().map(|&p| tri_vertex(p)).collect(),
            indices: (0..triangles.len() as u32 * 3).collect(),
            faces: triangles
                .iter()
                .map(|_| FaceMeta {
                    leaf_index: 0,
                    texture_index: 0,
                })
                .collect(),
        },
        texture_names: TextureNamesSection { names: Vec::new() },
        face_index_ranges: (0..triangles.len() as u32)
            .map(|face| FaceIndexRange {
                index_offset: face * 3,
                index_count: 3,
            })
            .collect(),
        face_ids: Vec::new(),
        see_through: Vec::new(),
        sky: Default::default(),
    }
}

fn soft_animated_light(origin: DVec3) -> MapLight {
    let mut light = animated_point_light(origin, 6.0);
    light.light_size = 1.5;
    light
}

/// Bakes `lights` over [`occluded_floor_geometry`] with no cache, then hands
/// the inputs and section to `check`.
fn with_occluded_floor_bake<R>(
    lights: &[MapLight],
    visibility: BounceVisibility,
    check: impl FnOnce(&DeltaBakeInputs<'_>, DeltaShVolumesSection) -> R,
) -> R {
    let geo = occluded_floor_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let envelope = AnimatedBakedLights::from_lights(lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &envelope,
    };
    let section = bake_delta_sh_volumes_with_visibility(
        &inputs,
        &inputs.own_flood(&crate::sh_bake::ShConfig { probe_spacing: 1.0 }),
        &crate::sh_bake::ShConfig { probe_spacing: 1.0 },
        None,
        &BakeControl::unrestricted(),
        visibility,
    )
    .0
    .expect("expected a section");
    check(&inputs, section)
}

/// Each dense sub-block keyed by `(cell, animated light index)`.
fn subblocks_by_cell_and_light(
    section: &DeltaShVolumesSection,
) -> std::collections::BTreeMap<(u32, u32), &[u16]> {
    let block = PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE;
    let mut blocks = std::collections::BTreeMap::new();
    for (cell, range) in section.affinity_offsets.windows(2).enumerate() {
        for entry in range[0] as usize..range[1] as usize {
            let light = section.affinity_lights[entry];
            let payload = &section.delta_subblocks[entry * block..(entry + 1) * block];
            blocks.insert((cell as u32, light), payload);
        }
    }
    blocks
}

/// Two soft animated lights reaching one cell bake on different seed axes,
/// so their one-sample bounces start each probe's stratified pass at
/// unrelated lattice samples instead of sharing one noise pattern that
/// adds linearly when the deltas compose. A shared cell in the penumbra
/// (one-sample differs from the full set there, so the sample drawn
/// matters) re-bakes to its stored bytes on the light's own axis and to
/// different bytes on the other light's axis.
#[test]
fn indirect_delta_lights_sharing_a_cell_sample_independently() {
    let lights = [
        soft_animated_light(DVec3::new(-1.0, 4.0, 0.0)),
        soft_animated_light(DVec3::new(1.0, 4.5, 0.5)),
    ];
    let axes = lights
        .each_ref()
        .map(|l| light_seed_axis(&unit_radiance_light(l)));
    assert_ne!(axes[0], axes[1]);
    with_occluded_floor_bake(&lights, BounceVisibility::OneSample, |inputs, section| {
        let full = bake_delta_sh_volumes_with_visibility(
            inputs,
            &inputs.own_flood(&crate::sh_bake::ShConfig { probe_spacing: 1.0 }),
            &crate::sh_bake::ShConfig { probe_spacing: 1.0 },
            None,
            &BakeControl::unrestricted(),
            BounceVisibility::FullSet(&crate::texel_footprint::NO_EMBEDDED_EMITTERS),
        )
        .0
        .expect("expected a section");
        let (blocks, full_blocks) = (
            subblocks_by_cell_and_light(&section),
            subblocks_by_cell_and_light(&full),
        );
        let shared: Vec<u32> = blocks
            .keys()
            .filter(|&&(cell, light)| light == 0 && blocks.contains_key(&(cell, 1)))
            .map(|&(cell, _)| cell)
            .collect();
        assert!(!shared.is_empty(), "the lights must share a cell");
        let in_penumbra = |cell: u32| {
            (0..2u32).all(|light| blocks[&(cell, light)] != full_blocks[&(cell, light)])
        };
        assert!(
            shared.iter().any(|&cell| in_penumbra(cell)),
            "some shared cell must lie in both lights' penumbrae"
        );
        for &cell in &shared {
            let rebake = |light: usize, axis| {
                bake_subblock(
                    inputs,
                    &unit_radiance_light(&lights[light]),
                    axis,
                    cell,
                    section.affinity_dims,
                    &probe_lattice(inputs.geometry, 1.0).expect("the fixture has geometry"),
                    BounceVisibility::OneSample,
                )
            };
            for (light, &axis) in axes.iter().enumerate() {
                let stored = blocks[&(cell, light as u32)];
                // The bake traces each light on its own content axis.
                assert_eq!(stored, &rebake(light, axis)[..]);
                if in_penumbra(cell) {
                    assert_ne!(
                        stored,
                        &rebake(light, axes[1 - light])[..],
                        "cell {cell}: light {light} baked the same bytes on the other light's axis"
                    );
                }
            }
            let lattice = crate::lightmap_bake::DEFAULT_AREA_SAMPLE_COUNT;
            let differing = (0..PROBES_PER_CELL)
                .filter(|&local| {
                    let probe = cell as u64 * PROBES_PER_CELL as u64 + local as u64;
                    let pass = |axis| {
                        (0..u64::from(lattice))
                            .map(move |ray| bounce_sample_index(probe, ray, axis, lattice))
                    };
                    pass(axes[0]).ne(pass(axes[1]))
                })
                .count();
            assert!(
                differing > PROBES_PER_CELL * 3 / 4,
                "cell {cell}: only {differing} of {PROBES_PER_CELL} probes differ"
            );
        }
    });
}

/// A light's sub-blocks depend on the light, not its position in the
/// animated-light list, so reordering lights never changes bytes under an
/// unchanged per-entry cache key; a re-bake is byte-identical.
#[test]
fn indirect_delta_subblocks_follow_the_light_not_its_list_position() {
    let a = soft_animated_light(DVec3::new(-1.0, 4.0, 0.0));
    let b = soft_animated_light(DVec3::new(1.0, 4.5, 0.5));
    let bake = |lights: &[MapLight], visibility| {
        with_occluded_floor_bake(lights, visibility, |_, section| section)
    };
    let ab = bake(&[a.clone(), b.clone()], BounceVisibility::OneSample);
    assert!(
        ab.delta_subblocks.iter().any(|&h| h != 0),
        "the fixture must bake a nonzero bounce"
    );
    assert_ne!(
        ab.to_bytes(),
        bake(
            &[a.clone(), b.clone()],
            BounceVisibility::FullSet(&crate::texel_footprint::NO_EMBEDDED_EMITTERS)
        )
        .to_bytes(),
        "the fixture's soft samples must matter"
    );
    assert_eq!(
        ab.to_bytes(),
        bake(&[a.clone(), b.clone()], BounceVisibility::OneSample).to_bytes(),
        "a re-bake must be byte-identical"
    );

    let ba = bake(&[b, a], BounceVisibility::OneSample);
    let (ab_blocks, ba_blocks) = (
        subblocks_by_cell_and_light(&ab),
        subblocks_by_cell_and_light(&ba),
    );
    assert_eq!(ab_blocks.len(), ba_blocks.len());
    for (&(cell, light), block) in &ab_blocks {
        assert_eq!(
            *block,
            ba_blocks[&(cell, 1 - light)],
            "cell {cell}: light {light} changed bytes when the list reordered"
        );
    }
}

#[test]
fn controlled_delta_bake_reports_every_affinity_entry_and_is_deterministic() {
    let geo = cube_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![animated_point_light(DVec3::new(-7.0, -7.0, -7.0), 1.5)];
    let envelope = AnimatedBakedLights::from_lights(&lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &envelope,
    };
    let config = crate::sh_bake::ShConfig { probe_spacing: 1.0 };

    let progress = crate::reporter::StageProgress::indeterminate();
    let control = BakeControl::new(
        std::sync::Arc::new(crate::governor::Governor::new(2, false)),
        &progress,
    );
    let first_section = bake_delta_sh_volumes_controlled(&inputs, &config, None, &control)
        .expect("expected first deterministic delta section");
    assert_eq!(progress.total(), Some(first_section.affinity_lights.len()));
    assert_eq!(progress.completed(), first_section.affinity_lights.len());
    let first = first_section.to_bytes();
    let second = bake_delta_sh_volumes(&inputs, &config)
        .expect("expected second deterministic delta section")
        .to_bytes();

    assert_eq!(first, second, "delta bake must be byte-identical");

    let cache_dir = std::env::temp_dir().join(format!(
        "postretro_indirect_delta_cache_test_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after unix epoch")
            .as_nanos(),
    ));
    let cache = StageCache::new(&cache_dir).expect("create indirect delta cache");
    let cached_progress = crate::reporter::StageProgress::indeterminate();
    let cached_control = BakeControl::new(
        std::sync::Arc::new(crate::governor::Governor::new(2, false)),
        &cached_progress,
    );
    let cached = bake_delta_sh_volumes_controlled(&inputs, &config, Some(&cache), &cached_control)
        .expect("expected cached delta section")
        .to_bytes();
    assert_eq!(
        cached_progress.total(),
        Some(first_section.affinity_lights.len())
    );
    assert_eq!(
        cached_progress.completed(),
        first_section.affinity_lights.len()
    );
    let warm_progress = crate::reporter::StageProgress::indeterminate();
    let warm_control = BakeControl::new(
        std::sync::Arc::new(crate::governor::Governor::new(2, false)),
        &warm_progress,
    );
    let warm = bake_delta_sh_volumes_controlled(&inputs, &config, Some(&cache), &warm_control)
        .expect("expected warm delta section")
        .to_bytes();
    assert_eq!(
        warm_progress.total(),
        Some(first_section.affinity_lights.len())
    );
    assert_eq!(
        warm_progress.completed(),
        first_section.affinity_lights.len()
    );

    assert_eq!(first, cached, "cached miss must preserve pre-drop bytes");
    assert_eq!(first, warm, "cached hit must preserve pre-drop bytes");
    let _ = std::fs::remove_dir_all(cache_dir);
}

#[test]
fn indirect_delta_cache_key_uses_unit_radiance_light_and_stage_version() {
    let mut authored = animated_point_light(DVec3::ZERO, 4.0);
    authored.color = [0.25, 0.5, 0.75];
    authored.intensity = 7.0;
    let unit = unit_radiance_light(&authored);

    let key = crate::delta_sh_cache::delta_sh_entry_cache_key(
        &crate::delta_sh_cache::DeltaShEntryKeyInputs {
            stage_id: INDIRECT_DELTA_SH_STAGE_ID,
            stage_version: INDIRECT_DELTA_SH_STAGE_VERSION,
            cell: [1, 1, 0],
            probe_spacing: 1.0,
            valid_probe_mask: u64::MAX,
            light: &unit,
            reach: &[11; 32],
            tracer_epoch: crate::ray_traversal::TRACER_EPOCH,
        },
    );
    let mut recolored = authored;
    recolored.color = [0.1, 0.2, 0.3];
    recolored.intensity = 0.1;
    let recolored_key = crate::delta_sh_cache::delta_sh_entry_cache_key(
        &crate::delta_sh_cache::DeltaShEntryKeyInputs {
            stage_id: INDIRECT_DELTA_SH_STAGE_ID,
            stage_version: INDIRECT_DELTA_SH_STAGE_VERSION,
            cell: [1, 1, 0],
            probe_spacing: 1.0,
            valid_probe_mask: u64::MAX,
            light: &unit_radiance_light(&recolored),
            reach: &[11; 32],
            tracer_epoch: crate::ray_traversal::TRACER_EPOCH,
        },
    );
    let bumped_version_key = crate::delta_sh_cache::delta_sh_entry_cache_key(
        &crate::delta_sh_cache::DeltaShEntryKeyInputs {
            stage_id: INDIRECT_DELTA_SH_STAGE_ID,
            stage_version: INDIRECT_DELTA_SH_STAGE_VERSION + 1,
            cell: [1, 1, 0],
            probe_spacing: 1.0,
            valid_probe_mask: u64::MAX,
            light: &unit,
            reach: &[11; 32],
            tracer_epoch: crate::ray_traversal::TRACER_EPOCH,
        },
    );

    assert_eq!(key.as_filename(), recolored_key.as_filename());
    assert_ne!(key.as_filename(), bumped_version_key.as_filename());
}

// --- Out-of-region drop (AC #2) ----------------------------------------

#[test]
fn emitted_probe_count_is_less_than_full_aabb_when_cells_are_clipped() {
    // A wide-range light in a two-leaf map with NO portal between the leaves:
    // its AABB spans the whole world, but the affinity decomposition only
    // keeps cells reachable through portals from the light's leaf. The
    // emitted-cell probe count must be strictly less than the full-AABB count.
    use crate::partition::{BspChild, BspNode};
    let tree = BspTree {
        nodes: vec![BspNode {
            plane_normal: DVec3::X,
            plane_distance: 0.0,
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
    let geo = cube_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let exterior: HashSet<usize> = HashSet::new();
    // Range 50 so the AABB covers the whole world; no portals → cells on the
    // far side of x=0 are dropped.
    let lights = vec![animated_point_light(DVec3::new(-4.0, 0.0, 0.0), 50.0)];
    let envelope = AnimatedBakedLights::from_lights(&lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &envelope,
    };
    let section = bake_delta_sh_volumes(&inputs, &crate::sh_bake::ShConfig { probe_spacing: 1.0 })
        .expect("expected a section");

    let emitted = section.affinity_lights.len() * PROBES_PER_CELL;
    let world = world_aabb_for_directional(&inputs);
    let full = full_aabb_probe_count(&lights[0], world, 1.0);
    assert!(
        emitted < full,
        "portal clip must drop probes: emitted {emitted} should be < full-AABB {full}"
    );
}

#[test]
fn empty_envelope_returns_none() {
    let geo = cube_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights: Vec<MapLight> = Vec::new();
    let envelope = AnimatedBakedLights::from_lights(&lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &envelope,
    };
    assert!(
        bake_delta_sh_volumes(&inputs, &crate::sh_bake::ShConfig { probe_spacing: 1.0 }).is_none()
    );
}

#[test]
fn empty_geometry_with_animated_lights_returns_none() {
    let geo = empty_geometry();
    let bvh = bvh::bvh::Bvh { nodes: Vec::new() };
    let prims: Vec<BvhPrimitive> = Vec::new();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![animated_point_light(DVec3::ZERO, 4.0)];
    let envelope = AnimatedBakedLights::from_lights(&lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &envelope,
    };

    assert!(
        bake_delta_sh_volumes(&inputs, &crate::sh_bake::ShConfig { probe_spacing: 1.0 }).is_none(),
        "empty geometry has no base probe grid, so animated-light deltas must be omitted",
    );
}

#[test]
fn section_round_trips_through_format_crate() {
    let geo = cube_geometry();
    let (bvh, prims, _) = build_bvh(&geo).unwrap();
    let tree = tree_all_empty();
    let exterior: HashSet<usize> = HashSet::new();
    let lights = vec![animated_point_light(DVec3::ZERO, 1.5)];
    let envelope = AnimatedBakedLights::from_lights(&lights);
    let inputs = DeltaBakeInputs {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &prims,
        geometry: &geo,
        tree: &tree,
        exterior_leaves: &exterior,
        portals: &[],
        animated_lights: &envelope,
    };
    let section = bake_delta_sh_volumes(&inputs, &crate::sh_bake::ShConfig { probe_spacing: 1.0 })
        .expect("expected a section");
    let bytes = section.to_bytes();
    let restored = DeltaShVolumesSection::from_bytes(&bytes).unwrap();
    assert_eq!(section, restored);
}
