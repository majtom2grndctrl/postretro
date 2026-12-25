use super::*;
use postretro_level_format::bsp::BspLeafRecord;
use postretro_level_format::bvh::{BVH_NODE_FLAG_LEAF, BvhLeaf, BvhNode as FlatBvhNode};
use postretro_level_format::cell_draw_index::{CellDrawIndexSection, Span};
use postretro_level_format::cell_visibility::CellVisibilitySection;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::texture_names::TextureNamesSection;
use std::io::Cursor;

fn sample_geo_result() -> GeometryResult {
    GeometryResult {
        geometry: GeometrySection {
            vertices: vec![
                Vertex::new(
                    [1.0, 2.0, 3.0],
                    [0.25, 0.75],
                    [0.0, 1.0, 0.0],
                    [1.0, 0.0, 0.0],
                    true,
                    [0.0, 0.0],
                    0,
                ),
                Vertex::new(
                    [4.0, 5.0, 6.0],
                    [0.5, 0.0],
                    [0.0, 1.0, 0.0],
                    [1.0, 0.0, 0.0],
                    true,
                    [0.0, 0.0],
                    0,
                ),
                Vertex::new(
                    [7.0, 8.0, 9.0],
                    [1.0, 1.0],
                    [0.0, 1.0, 0.0],
                    [1.0, 0.0, 0.0],
                    true,
                    [0.0, 0.0],
                    0,
                ),
            ],
            indices: vec![0, 1, 2],
            faces: vec![FaceMeta {
                leaf_index: 0,
                texture_index: 0,
            }],
        },
        texture_names: TextureNamesSection {
            names: vec!["test_texture".to_string()],
        },
        face_index_ranges: vec![crate::geometry::FaceIndexRange {
            index_offset: 0,
            index_count: 3,
        }],
        face_ids: Vec::new(),
        see_through: Vec::new(),
    }
}

fn empty_geo_result() -> GeometryResult {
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
    }
}

fn sample_leaves() -> BspLeavesSection {
    BspLeavesSection {
        leaves: vec![
            BspLeafRecord {
                face_start: 0,
                face_count: 1,
                bounds_min: [0.0, 0.0, 0.0],
                bounds_max: [32.0, 64.0, 64.0],
                is_solid: 0,
            },
            BspLeafRecord {
                face_start: 0,
                face_count: 0,
                bounds_min: [32.0, 0.0, 0.0],
                bounds_max: [64.0, 64.0, 64.0],
                is_solid: 1,
            },
        ],
    }
}

fn empty_draw_leaves() -> BspLeavesSection {
    let mut leaves = sample_leaves();
    leaves.leaves[0].face_count = 0;
    leaves
}

fn sample_tree() -> BspTree {
    BspTree {
        nodes: vec![crate::partition::BspNode {
            plane_normal: glam::DVec3::X,
            plane_distance: 32.0,
            front: crate::partition::BspChild::Leaf(0),
            back: crate::partition::BspChild::Leaf(1),
            parent: None,
        }],
        leaves: vec![
            crate::partition::BspLeaf {
                face_indices: vec![0],
                bounds: crate::partition::Aabb {
                    min: glam::DVec3::new(0.0, 0.0, 0.0),
                    max: glam::DVec3::new(32.0, 64.0, 64.0),
                },
                is_solid: false,
                defining_planes: Vec::new(),
            },
            crate::partition::BspLeaf {
                face_indices: Vec::new(),
                bounds: crate::partition::Aabb {
                    min: glam::DVec3::new(32.0, 0.0, 0.0),
                    max: glam::DVec3::new(64.0, 64.0, 64.0),
                },
                is_solid: true,
                defining_planes: Vec::new(),
            },
        ],
    }
}

fn sample_bvh() -> BvhSection {
    BvhSection {
        nodes: vec![FlatBvhNode {
            aabb_min: [0.0, 0.0, 0.0],
            skip_index: 1,
            aabb_max: [1.0, 1.0, 1.0],
            left_child_or_leaf_index: 0,
            flags: BVH_NODE_FLAG_LEAF,
            _padding: 0,
        }],
        leaves: vec![BvhLeaf {
            aabb_min: [0.0, 0.0, 0.0],
            material_bucket_id: 0,
            aabb_max: [1.0, 1.0, 1.0],
            index_offset: 0,
            index_count: 3,
            cell_id: 0,
            chunk_range_start: 0,
            chunk_range_count: 0,
        }],
        root_node_index: 0,
    }
}

fn empty_bvh() -> BvhSection {
    BvhSection {
        nodes: Vec::new(),
        leaves: Vec::new(),
        root_node_index: 0,
    }
}

fn sample_cell_draw_index_section() -> CellDrawIndexSection {
    CellDrawIndexSection {
        cell_count: 2,
        span_count: 1,
        cell_span_offset: vec![0, 1, 1],
        spans: vec![Span {
            leaf_start: 0,
            leaf_count: 1,
        }],
    }
}

fn minimal_kinematic_geometry_section() -> KinematicGeometrySection {
    use postretro_level_format::kinematic_geometry::{
        KinematicFaceMeta, KinematicMoverRecord, KinematicWaypointRecord,
    };

    let geometry = sample_geo_result().geometry;
    KinematicGeometrySection {
        movers: vec![KinematicMoverRecord {
            mover_id: 0,
            name: "lift_a".to_string(),
            tags: vec!["platform".to_string()],
            origin: [0.0, 0.0, 0.0],
            path: "wp_a".to_string(),
            speed: 1.0,
            wait_ms: 0.0,
            move_mode: 0,
            start_on_spawn: true,
            vertices: geometry.vertices,
            indices: geometry.indices,
            face_meta: geometry
                .faces
                .iter()
                .map(|face| KinematicFaceMeta {
                    leaf_index: face.leaf_index,
                    texture_index: face.texture_index,
                    source_brush: 0,
                })
                .collect(),
            spin_axis: [0.0; 3],
            spin_speed_deg_s: 0.0,
            spin_accel_deg_s2: 0.0,
            carry_yaw: false,
            block_policy: "displace".to_string(),
            crush_damage: 0.0,
            crush_interval_ms: 0.0,
            auto_close_ms: None,
            open_event: None,
            close_event: None,
            blocked_event: None,
            crush_event: None,
            sealed_portal_ids: Vec::new(),
            carried_lights: Vec::new(),
            open_sound: None,
            close_sound: None,
            blocked_sound: None,
            crush_sound: None,
            crush_damage_type: None,
        }],
        waypoints: vec![
            KinematicWaypointRecord {
                name: "wp_a".to_string(),
                next: "wp_b".to_string(),
                origin: [0.0, 0.0, 0.0],
            },
            KinematicWaypointRecord {
                name: "wp_b".to_string(),
                next: String::new(),
                origin: [0.0, 1.0, 0.0],
            },
        ],
    }
}

fn empty_alpha_lights() -> AlphaLightsSection {
    AlphaLightsSection::default()
}

fn empty_light_influence() -> LightInfluenceSection {
    LightInfluenceSection::default()
}

fn empty_sh_volume() -> OctahedralShVolumeSection {
    use postretro_level_format::lightmap::IRRADIANCE_FORMAT_RGBA16F;

    OctahedralShVolumeSection {
        grid_origin: [0.0, 0.0, 0.0],
        cell_size: [1.0, 1.0, 1.0],
        grid_dimensions: [0, 0, 0],
        probe_stride: postretro_level_format::sh_volume::OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_DIMENSION,
        tile_border: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_dimensions: [0, 0],
        layer_count: 0,
        tiles_per_layer: 0,
        atlas_tiles_per_row: 0,
        probes: Vec::new(),
        irradiance_format: IRRADIANCE_FORMAT_RGBA16F,
        compact_atlas: Vec::new(),
        animation_descriptors: Vec::new(),
        slot_for_map_light: Vec::new(),
    }
}

fn minimal_direct_sh_volume() -> DirectShVolumeSection {
    use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
    use postretro_level_format::octahedral::{
        DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
        irradiance_atlas_array_layout,
    };

    let grid = [1, 1, 1];
    let tile_dimension = DEFAULT_IRRADIANCE_TILE_DIMENSION;
    let atlas_layout = irradiance_atlas_array_layout(grid, tile_dimension, 8192).unwrap();
    let atlas_dimensions = [atlas_layout.atlas_width, atlas_layout.atlas_height];
    let padded_w = atlas_dimensions[0].div_ceil(4) * 4;
    let padded_h = atlas_dimensions[1].div_ceil(4) * 4;
    let atlas_len = atlas_layout.layer_count as usize * (padded_w / 4 * padded_h / 4) as usize * 16;

    DirectShVolumeSection {
        grid_origin: [0.0, 0.0, 0.0],
        cell_size: [1.0, 1.0, 1.0],
        grid_dimensions: grid,
        tile_dimension,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_dimensions,
        layer_count: atlas_layout.layer_count,
        tiles_per_layer: atlas_layout.tiles_per_layer,
        atlas_tiles_per_row: atlas_layout.atlas_tiles_per_row,
        irradiance_format: IRRADIANCE_FORMAT_BC6H,
        atlas: vec![0; atlas_len],
    }
}

fn minimal_sh_volume() -> OctahedralShVolumeSection {
    use postretro_level_format::lightmap::IRRADIANCE_FORMAT_BC6H;
    use postretro_level_format::octahedral::{
        DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
        irradiance_atlas_array_layout,
    };
    use postretro_level_format::sh_volume::{AnimationDescriptor, OctahedralShProbe};

    let grid = [1, 1, 1];
    let tile_dimension = DEFAULT_IRRADIANCE_TILE_DIMENSION;
    let atlas_layout = irradiance_atlas_array_layout(grid, tile_dimension, 8192).unwrap();
    let atlas_dimensions = [atlas_layout.atlas_width, atlas_layout.atlas_height];
    let padded_w = atlas_dimensions[0].div_ceil(4) * 4;
    let padded_h = atlas_dimensions[1].div_ceil(4) * 4;
    let atlas_len = atlas_layout.layer_count as usize * (padded_w / 4 * padded_h / 4) as usize * 16;
    OctahedralShVolumeSection {
        grid_origin: [0.0; 3],
        cell_size: [1.0; 3],
        grid_dimensions: grid,
        probe_stride: postretro_level_format::sh_volume::OCTAHEDRAL_PROBE_STRIDE,
        tile_dimension,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        atlas_dimensions,
        layer_count: atlas_layout.layer_count,
        tiles_per_layer: atlas_layout.tiles_per_layer,
        atlas_tiles_per_row: atlas_layout.atlas_tiles_per_row,
        probes: vec![OctahedralShProbe {
            validity: 1,
            ..OctahedralShProbe::default()
        }],
        irradiance_format: IRRADIANCE_FORMAT_BC6H,
        compact_atlas: vec![0; atlas_len],
        animation_descriptors: vec![AnimationDescriptor::default()],
        slot_for_map_light: Vec::new(),
    }
}

fn minimal_direct_sh_delta_volumes() -> DirectShDeltaVolumesSection {
    use postretro_level_format::delta_sh_volumes::{
        AFFINITY_FACTOR, DEFAULT_DELTA_PROBE_F16_STRIDE, PROBES_PER_CELL,
    };
    use postretro_level_format::octahedral::{
        DEFAULT_IRRADIANCE_TILE_BORDER, DEFAULT_IRRADIANCE_TILE_DIMENSION,
    };

    DirectShDeltaVolumesSection {
        affinity_factor: AFFINITY_FACTOR,
        affinity_dims: [1, 1, 1],
        tile_dimension: DEFAULT_IRRADIANCE_TILE_DIMENSION,
        tile_border: DEFAULT_IRRADIANCE_TILE_BORDER,
        valid_probe_masks: vec![u64::MAX],
        cell_levels: vec![0u8; 1],
        affinity_offsets: vec![0, 1],
        affinity_lights: vec![0],
        delta_subblocks: vec![0; PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE],
    }
}

/// One affinity cell, one light, every probe valid: a nonempty body for the
/// id 27 and id 45 body checks.
fn one_cell_animated_delta() -> AnimatedDirectShDeltaVolumesSection {
    use postretro_level_format::delta_sh_volumes::{
        DEFAULT_DELTA_PROBE_F16_STRIDE, PROBES_PER_CELL,
    };

    AnimatedDirectShDeltaVolumesSection {
        affinity_dims: [1, 1, 1],
        animation_descriptor_indices: vec![0],
        valid_probe_masks: vec![u64::MAX],
        cell_levels: vec![0u8; 1],
        affinity_offsets: vec![0, 1],
        affinity_lights: vec![0],
        delta_subblocks: vec![0; PROBES_PER_CELL * DEFAULT_DELTA_PROBE_F16_STRIDE],
        ..minimal_animated_direct_sh_delta_volumes()
    }
}

fn one_cell_delta() -> DeltaShVolumesSection {
    let animated = one_cell_animated_delta();
    DeltaShVolumesSection {
        affinity_factor: animated.affinity_factor,
        affinity_dims: animated.affinity_dims,
        tile_dimension: animated.tile_dimension,
        tile_border: animated.tile_border,
        animation_descriptor_indices: animated.animation_descriptor_indices,
        valid_probe_masks: animated.valid_probe_masks,
        cell_levels: animated.cell_levels,
        affinity_offsets: animated.affinity_offsets,
        affinity_lights: animated.affinity_lights,
        delta_subblocks: animated.delta_subblocks,
    }
}

fn minimal_animated_direct_sh_delta_volumes() -> AnimatedDirectShDeltaVolumesSection {
    AnimatedDirectShDeltaVolumesSection {
        affinity_factor: AFFINITY_FACTOR,
        affinity_dims: [0, 0, 0],
        tile_dimension: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_DIMENSION,
        tile_border: postretro_level_format::octahedral::DEFAULT_IRRADIANCE_TILE_BORDER,
        animation_descriptor_indices: Vec::new(),
        valid_probe_masks: Vec::new(),
        cell_levels: Vec::new(),
        affinity_offsets: vec![0],
        affinity_lights: Vec::new(),
        delta_subblocks: Vec::new(),
    }
}

#[test]
fn direct_delta_csr_shape_uses_the_per_cell_valid_probe_masks() {
    use postretro_level_format::delta_sh_volumes::DEFAULT_DELTA_PROBE_F16_STRIDE;

    let mut section = minimal_direct_sh_delta_volumes();
    section.affinity_dims = [2, 1, 1];
    section.valid_probe_masks = vec![(1u64 << 1) | (1u64 << 63), 0];
    section.cell_levels = vec![0u8; 2];
    section.affinity_offsets = vec![0, 1, 2];
    section.affinity_lights = vec![0, 0];
    section.delta_subblocks = vec![0; 2 * DEFAULT_DELTA_PROBE_F16_STRIDE];

    assert!(direct_sh_delta_has_valid_csr_shape(&section));

    section.delta_subblocks.push(0);
    assert!(
        !direct_sh_delta_has_valid_csr_shape(&section),
        "the pack guard must reject a dense-64 payload when the descriptor stores only two tiles"
    );
}

#[test]
fn scatter_pack_guard_withholds_encoded_section_above_cap() {
    let section = AnimatedBillboardDirectScatterDeltaVolumesSection {
        animation_descriptor_indices: vec![0],
        affinity_factor: 4,
        affinity_dims: [1, 1, 1],
        affinity_offsets: vec![0, 1],
        affinity_lights: vec![0],
        delta_rgba: vec![0; 64 * 4],
    };
    let encoded_bytes = section.encoded_len().expect("fixture encoded size");

    assert!(scatter_section_fits_pack_cap_with_limit(
        &section,
        encoded_bytes,
    ));
    assert!(!scatter_section_fits_pack_cap_with_limit(
        &section,
        encoded_bytes - 1,
    ));
}

fn placeholder_lightmap() -> LightmapSection {
    LightmapSection::empty(2)
}

/// `extents.len()` BC6H blocks at the given extents, direction scale 2.
fn lightmap_with_blocks(extents: &[(u16, u16)]) -> LightmapSection {
    use postretro_level_format::lightmap::LightmapBlock;
    let mut section = LightmapSection::empty(2);
    let header = section.header();
    section.blocks = extents
        .iter()
        .enumerate()
        .map(|(cell, &(w, h))| LightmapBlock {
            codec: postretro_level_format::coded_plane::BlockCodec::Raw,
            cell_id: cell as u32,
            width: w,
            height: h,
            irradiance: vec![0; header.irradiance_len(w.into(), h.into()).unwrap() as usize],
            direction: vec![0; header.direction_len(w.into(), h.into()).unwrap() as usize],
        })
        .collect();
    section
}

/// Fully visible groups for each of `lightmap`'s blocks, and one unowned
/// entry per face of [`sample_geo_result`], the geometry every shadowmask
/// pack fixture writes beside it.
fn shadowmask_for(lightmap: &LightmapSection) -> ShadowmaskAtlasSection {
    ShadowmaskAtlasSection::whole_block(
        vec![
            postretro_level_format::shadowmask_atlas::NO_FACE_OWNERS;
            sample_geo_result().geometry.faces.len()
        ],
        lightmap
            .blocks
            .iter()
            .map(|block| {
                let len = postretro_level_format::shadowmask_atlas::group_plane_len(
                    block.width.into(),
                    block.height.into(),
                )
                .unwrap() as usize;
                [vec![255; len], vec![255; len]]
            })
            .collect(),
        lightmap.blocks.iter().map(|b| (b.width, b.height)),
    )
}

fn minimal_shadowmask_atlas() -> ShadowmaskAtlasSection {
    shadowmask_for(&lightmap_with_blocks(&[(4, 4)]))
}

fn placeholder_chunk_light_list() -> ChunkLightListSection {
    ChunkLightListSection::placeholder()
}

// Regression: changing the NavMesh body epoch accidentally changed the PRL table epoch.
#[test]
fn packed_navmesh_keeps_container_version_one_and_body_at_current_version() {
    let navmesh = NavMeshSection {
        version: postretro_level_format::navmesh::NAVMESH_VERSION,
        origin: [0.0, 0.0, 0.0],
        cell_size: 0.25,
        dim_x: 1,
        dim_z: 1,
        agent_radius: 0.4,
        agent_height: 1.8,
        step_height: 0.5,
        max_slope_deg: 45.0,
        regions: vec![postretro_level_format::navmesh::NavRegion {
            x0: 0,
            z0: 0,
            x1: 1,
            z1: 1,
            floor_y_min: 0.0,
            floor_y_max: 0.0,
        }],
        portals: Vec::new(),
        gates: Vec::new(),
        links: Vec::new(),
    };
    let sections = vec![postretro_level_format::SectionBlob {
        section_id: SectionId::NavMesh as u32,
        version: NAVMESH_CONTAINER_VERSION,
        data: navmesh.to_bytes(),
    }];

    let mut prl_bytes = Vec::new();
    postretro_level_format::write_prl(&mut prl_bytes, &sections)
        .expect("navmesh PRL should serialize");

    let mut cursor = Cursor::new(&prl_bytes);
    let meta = read_container(&mut cursor).expect("navmesh PRL table should decode");
    let entry = meta
        .find_section(SectionId::NavMesh as u32)
        .expect("navmesh table entry should exist");
    assert_eq!(entry.version, 1, "E10 must not change the PRL table epoch");

    let body = read_section_data(&mut cursor, &meta, SectionId::NavMesh as u32)
        .expect("navmesh body should be readable")
        .expect("navmesh body should exist");
    let decoded = NavMeshSection::from_bytes(&body).expect("navmesh body should decode");
    assert_eq!(
        decoded.version,
        postretro_level_format::navmesh::NAVMESH_VERSION,
        "the body carries its own version, apart from the table epoch"
    );
}

#[test]
fn encode_cells_preserves_leaf_ids_and_derives_sorted_unique_portal_refs() {
    let leaves = BspLeavesSection {
        leaves: vec![
            BspLeafRecord {
                face_start: 5,
                face_count: 2,
                bounds_min: [0.0, 0.0, 0.0],
                bounds_max: [1.0, 1.0, 1.0],
                is_solid: 0,
            },
            BspLeafRecord {
                face_start: 0,
                face_count: 0,
                bounds_min: [1.0, 0.0, 0.0],
                bounds_max: [2.0, 1.0, 1.0],
                is_solid: 0,
            },
            BspLeafRecord {
                face_start: 99,
                face_count: 0,
                bounds_min: [2.0, 0.0, 0.0],
                bounds_max: [3.0, 1.0, 1.0],
                is_solid: 0,
            },
            BspLeafRecord {
                face_start: 42,
                face_count: 0,
                bounds_min: [3.0, 0.0, 0.0],
                bounds_max: [4.0, 1.0, 1.0],
                is_solid: 1,
            },
        ],
    };
    let portals = PortalsSection {
        vertices: Vec::new(),
        portals: vec![
            PortalRecord {
                vertex_start: 0,
                vertex_count: 0,
                front_leaf: 0,
                back_leaf: 1,
            },
            PortalRecord {
                vertex_start: 0,
                vertex_count: 0,
                front_leaf: 1,
                back_leaf: 2,
            },
            PortalRecord {
                vertex_start: 0,
                vertex_count: 0,
                front_leaf: 1,
                back_leaf: 1,
            },
        ],
    };
    let exterior = HashSet::from([2usize]);

    let section = encode_cells(&leaves, &portals, &exterior).unwrap();

    assert_eq!(section.cells.len(), 4);
    assert_eq!(section.cells[0].flags, CELL_FLAG_DRAWABLE);
    assert_eq!(section.cells[0].face_start, 5);
    assert_eq!(section.cells[1].flags, 0, "empty interior is not exterior");
    assert_eq!(section.cells[2].flags, CELL_FLAG_EXTERIOR);
    assert_eq!(section.cells[2].face_start, 0);
    assert_eq!(section.cells[3].flags, CELL_FLAG_SOLID);
    assert_eq!(section.cells[3].face_start, 0);

    let cell_1_refs = &section.portal_refs[section.cells[1].portal_ref_start as usize
        ..(section.cells[1].portal_ref_start + section.cells[1].portal_ref_count) as usize];
    assert_eq!(cell_1_refs, &[0, 1, 2]);
}

#[test]
fn pack_write_portals_produces_valid_prl_file() {
    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let output = dir.join("test_pack_portals.prl");

    let geo_result = sample_geo_result();
    let leaves = sample_leaves();
    let portals = PortalsSection {
        vertices: vec![[32.0, 0.0, 0.0], [32.0, 64.0, 0.0], [32.0, 64.0, 64.0]],
        portals: vec![PortalRecord {
            vertex_start: 0,
            vertex_count: 3,
            front_leaf: 0,
            back_leaf: 1,
        }],
    };
    let bvh = sample_bvh();

    let alpha_lights = empty_alpha_lights();
    let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
    let animated_direct_sh_delta_volumes = minimal_animated_direct_sh_delta_volumes();
    let cell_visibility_section = CellVisibilitySection {
        cell_count: 2,
        component_ids: vec![0, 0],
        coupled_pairs: vec![],
    };
    pack_and_write_portals(
        &output,
        &geo_result,
        &texture_cache_keys,
        &leaves,
        &sample_tree(),
        &portals,
        &HashSet::new(),
        &bvh,
        &[],
        &alpha_lights,
        &empty_light_influence(),
        &empty_sh_volume(),
        None,
        None,
        None,
        None,
        &placeholder_lightmap(),
        &placeholder_chunk_light_list(),
        None,
        None,
        None,
        None,
        None,
        None,
        &FogVolumesSection::default(),
        None,
        None,
        None,
        None,
        None,
        Some(&sample_cell_draw_index_section()),
        Some(&cell_visibility_section),
        Some(&animated_direct_sh_delta_volumes),
    )
    .expect("pack_and_write_portals should succeed");

    let data = std::fs::read(&output).expect("should read output file");
    assert_eq!(&data[0..4], b"PRL\0");

    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    // Baseline modern sections plus CellVisibility, section 45,
    // always-emitted FogVolumes, EnvironmentVolumes, Emissive and
    // SurfaceClass, the required CellDrawIndex, and ProbeDepthTiles beside
    // id 34.
    assert_eq!(meta.header.section_count, 21);
    assert!(
        meta.find_section(SectionId::EnvironmentVolumes as u32)
            .is_some()
    );
    assert!(meta.find_section(SectionId::Emissive as u32).is_some());
    assert!(meta.find_section(SectionId::SurfaceClass as u32).is_some());
    assert!(
        meta.find_section(SectionId::ClusterDirectory as u32)
            .is_some()
    );

    assert!(meta.find_section(SectionId::Geometry as u32).is_some());
    assert!(meta.find_section(SectionId::TextureNames as u32).is_some());
    assert!(
        meta.find_section(SectionId::TextureCacheKeys as u32)
            .is_some()
    );
    assert!(meta.find_section(SectionId::BspNodes as u32).is_none());
    assert!(meta.find_section(SectionId::BspLeaves as u32).is_none());
    assert!(meta.find_section(SectionId::Cells as u32).is_some());
    assert!(meta.find_section(SectionId::CellLocator as u32).is_some());
    assert!(meta.find_section(SectionId::Portals as u32).is_some());
    assert!(meta.find_section(SectionId::Bvh as u32).is_some());
    assert!(meta.find_section(SectionId::CellDrawIndex as u32).is_some());
    assert!(
        meta.find_section(SectionId::CellVisibility as u32)
            .is_some()
    );
    assert!(meta.find_section(SectionId::AlphaLights as u32).is_some());
    assert!(
        meta.find_section(SectionId::LightInfluence as u32)
            .is_some()
    );
    assert!(
        meta.find_section(SectionId::OctahedralShVolume as u32)
            .is_some()
    );
    assert!(meta.find_section(SectionId::Lightmap as u32).is_some());
    assert!(
        meta.find_section(SectionId::AnimatedDirectShDeltaVolumes as u32)
            .is_some(),
        "the baked animated direct delta must reach PRL serialization"
    );
    assert!(
        meta.find_section(SectionId::DirectShVolume as u32)
            .is_none(),
        "the section-45-only path must not require a static direct-SH base"
    );

    let _ = std::fs::remove_file(&output);
}

#[test]
fn pack_write_emits_kinematic_geometry_section_when_present() {
    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let output = dir.join("test_pack_kinematic_geometry.prl");

    let geo_result = sample_geo_result();
    let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
    let kinematic = minimal_kinematic_geometry_section();
    pack_and_write_portals(
        &output,
        &geo_result,
        &texture_cache_keys,
        &sample_leaves(),
        &sample_tree(),
        &PortalsSection {
            vertices: vec![],
            portals: vec![],
        },
        &HashSet::new(),
        &sample_bvh(),
        &[],
        &empty_alpha_lights(),
        &empty_light_influence(),
        &empty_sh_volume(),
        None,
        None,
        None,
        None,
        &placeholder_lightmap(),
        &placeholder_chunk_light_list(),
        None,
        None,
        None,
        None,
        None,
        None,
        &FogVolumesSection::default(),
        None,
        None,
        None,
        Some(&kinematic),
        None,
        Some(&sample_cell_draw_index_section()),
        None,
        None,
    )
    .expect("pack should succeed");

    let data = std::fs::read(&output).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::KinematicGeometry as u32)
            .is_some()
    );

    let _ = std::fs::remove_file(&output);
}

#[test]
fn pack_write_emits_entity_shadow_lights_only_with_direct_sh_and_usable_deltas() {
    fn write_with(
        output: &Path,
        direct_sh_volume: Option<&DirectShVolumeSection>,
        entity_shadow_lights: Option<&EntityShadowLightsSection>,
        direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
    ) {
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
        pack_and_write_portals(
            output,
            &sample_geo_result(),
            &texture_cache_keys,
            &sample_leaves(),
            &sample_tree(),
            &PortalsSection {
                vertices: vec![],
                portals: vec![],
            },
            &HashSet::new(),
            &sample_bvh(),
            &[],
            &empty_alpha_lights(),
            &empty_light_influence(),
            &minimal_sh_volume(),
            direct_sh_volume,
            entity_shadow_lights,
            direct_sh_delta_volumes,
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            Some(&sample_cell_draw_index_section()),
            None,
            None,
        )
        .expect("pack should succeed");
    }

    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let direct = minimal_direct_sh_volume();
    let selected = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let delta = minimal_direct_sh_delta_volumes();

    let output_with_direct = dir.join("test_pack_entity_shadow_with_direct.prl");
    write_with(
        &output_with_direct,
        Some(&direct),
        Some(&selected),
        Some(&delta),
    );
    let data = std::fs::read(&output_with_direct).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::EntityShadowLights as u32)
            .is_some()
    );

    let output_without_delta = dir.join("test_pack_entity_shadow_without_delta.prl");
    write_with(&output_without_delta, Some(&direct), Some(&selected), None);
    let data = std::fs::read(&output_without_delta).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::EntityShadowLights as u32)
            .is_none()
    );

    let output_without_direct = dir.join("test_pack_entity_shadow_without_direct.prl");
    write_with(&output_without_direct, None, Some(&selected), Some(&delta));
    let data = std::fs::read(&output_without_direct).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::EntityShadowLights as u32)
            .is_none()
    );

    let empty_selection = EntityShadowLightsSection {
        light_indices: Vec::new(),
    };
    let output_empty = dir.join("test_pack_entity_shadow_empty_selection.prl");
    write_with(&output_empty, Some(&direct), Some(&empty_selection), None);
    let data = std::fs::read(&output_empty).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::EntityShadowLights as u32)
            .is_none()
    );

    let _ = std::fs::remove_file(&output_with_direct);
    let _ = std::fs::remove_file(&output_without_delta);
    let _ = std::fs::remove_file(&output_without_direct);
    let _ = std::fs::remove_file(&output_empty);
}

// The legacy public helper emits no id 50, so nothing but the bodies
// could load its SH: it writes them whatever the flag would say.
#[test]
fn pack_without_id_50_writes_every_sh_body() {
    use postretro_level_format::sh_body::{ShBodyPresence, read_sh_body_presence};

    let output = std::env::temp_dir()
        .join("postretro_test_pack")
        .join("test_pack_without_id_50_writes_sh_bodies.prl");
    let _ = std::fs::create_dir_all(output.parent().unwrap());
    let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
    let direct = minimal_direct_sh_volume();
    let selected = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let delta = minimal_direct_sh_delta_volumes();
    let animated_delta = one_cell_delta();
    let animated_direct = one_cell_animated_delta();
    pack_and_write_portals(
        &output,
        &sample_geo_result(),
        &texture_cache_keys,
        &sample_leaves(),
        &sample_tree(),
        &PortalsSection {
            vertices: vec![],
            portals: vec![],
        },
        &HashSet::new(),
        &sample_bvh(),
        &[],
        &empty_alpha_lights(),
        &empty_light_influence(),
        &minimal_sh_volume(),
        Some(&direct),
        Some(&selected),
        Some(&delta),
        None,
        &placeholder_lightmap(),
        &placeholder_chunk_light_list(),
        None,
        None,
        None,
        Some(&animated_delta),
        None,
        None,
        &FogVolumesSection::default(),
        None,
        None,
        None,
        None,
        None,
        Some(&sample_cell_draw_index_section()),
        None,
        Some(&animated_direct),
    )
    .expect("pack should succeed");

    let data = std::fs::read(&output).expect("should read output file");
    let _ = std::fs::remove_file(&output);
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::ClusterShPayloads as u32)
            .is_none()
    );
    let mut section = |id: SectionId| {
        read_section_data(&mut cursor, &meta, id as u32)
            .expect("section reads")
            .unwrap_or_else(|| panic!("{id:?} is written"))
    };
    let base = section(SectionId::OctahedralShVolume);
    let direct_bytes = section(SectionId::DirectShVolume);
    let delta_bytes = section(SectionId::DirectShDeltaVolumes);
    let id_27 = section(SectionId::DeltaShVolumes);
    let id_45 = section(SectionId::AnimatedDirectShDeltaVolumes);
    for (id, bytes) in [
        (SectionId::OctahedralShVolume, &base),
        (SectionId::DirectShVolume, &direct_bytes),
        (SectionId::DirectShDeltaVolumes, &delta_bytes),
        (SectionId::DeltaShVolumes, &id_27),
        (SectionId::AnimatedDirectShDeltaVolumes, &id_45),
    ] {
        assert_eq!(
            read_sh_body_presence(id, bytes).expect("flag reads"),
            ShBodyPresence::Present,
            "{id:?}"
        );
    }
    assert_eq!(
        OctahedralShVolumeSection::from_bytes(&base)
            .expect("id 34 decodes whole")
            .compact_atlas,
        minimal_sh_volume().compact_atlas
    );
    assert_eq!(
        DirectShVolumeSection::from_bytes(&direct_bytes)
            .expect("id 35 decodes whole")
            .atlas,
        direct.atlas
    );
    assert_eq!(
        DirectShDeltaVolumesSection::from_bytes(&delta_bytes)
            .expect("id 41 decodes whole")
            .delta_subblocks,
        delta.delta_subblocks
    );
    assert_eq!(
        DeltaShVolumesSection::from_bytes(&id_27)
            .expect("id 27 decodes whole")
            .delta_subblocks,
        animated_delta.delta_subblocks
    );
    assert_eq!(
        AnimatedDirectShDeltaVolumesSection::from_bytes(&id_45)
            .expect("id 45 decodes whole")
            .delta_subblocks,
        animated_direct.delta_subblocks
    );
}

#[test]
fn pack_write_emits_direct_sh_delta_only_with_direct_sh_and_selection() {
    fn write_with(
        output: &Path,
        direct_sh_volume: Option<&DirectShVolumeSection>,
        entity_shadow_lights: Option<&EntityShadowLightsSection>,
        direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
    ) {
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
        pack_and_write_portals(
            output,
            &sample_geo_result(),
            &texture_cache_keys,
            &sample_leaves(),
            &sample_tree(),
            &PortalsSection {
                vertices: vec![],
                portals: vec![],
            },
            &HashSet::new(),
            &sample_bvh(),
            &[],
            &empty_alpha_lights(),
            &empty_light_influence(),
            &minimal_sh_volume(),
            direct_sh_volume,
            entity_shadow_lights,
            direct_sh_delta_volumes,
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            Some(&sample_cell_draw_index_section()),
            None,
            None,
        )
        .expect("pack should succeed");
    }

    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let direct = minimal_direct_sh_volume();
    let selected = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let delta = minimal_direct_sh_delta_volumes();

    let output_all = dir.join("test_pack_direct_delta_all_inputs.prl");
    write_with(&output_all, Some(&direct), Some(&selected), Some(&delta));
    let data = std::fs::read(&output_all).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::DirectShDeltaVolumes as u32)
            .is_some()
    );

    let output_no_selection = dir.join("test_pack_direct_delta_no_selection.prl");
    write_with(&output_no_selection, Some(&direct), None, Some(&delta));
    let data = std::fs::read(&output_no_selection).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::DirectShDeltaVolumes as u32)
            .is_none()
    );

    let output_no_direct = dir.join("test_pack_direct_delta_no_direct.prl");
    write_with(&output_no_direct, None, Some(&selected), Some(&delta));
    let data = std::fs::read(&output_no_direct).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::DirectShDeltaVolumes as u32)
            .is_none()
    );

    let partial_selection = EntityShadowLightsSection {
        light_indices: vec![0, 1],
    };
    let output_partial = dir.join("test_pack_direct_delta_partial_selection.prl");
    write_with(
        &output_partial,
        Some(&direct),
        Some(&partial_selection),
        Some(&delta),
    );
    let data = std::fs::read(&output_partial).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::DirectShDeltaVolumes as u32)
            .is_none()
    );
    assert!(
        meta.find_section(SectionId::EntityShadowLights as u32)
            .is_none()
    );

    let _ = std::fs::remove_file(&output_all);
    let _ = std::fs::remove_file(&output_no_selection);
    let _ = std::fs::remove_file(&output_no_direct);
    let _ = std::fs::remove_file(&output_partial);
}

#[test]
fn shadowmask_footprint_payload_is_half_the_raw_rgba_arithmetic() {
    let (width, height, block_count) = (64u32, 32u32, 3u32);
    let raw_payload = (width * height * block_count * 4) as usize;
    let lightmap = lightmap_with_blocks(&[(64, 32); 3]);
    let shadowmask = shadowmask_for(&lightmap);
    let blob_bytes: usize = shadowmask
        .blocks
        .iter()
        .map(|[a, b]| a.len() + b.len())
        .sum();
    let header_and_owner_table = shadowmask.byte_len() - blob_bytes;
    let output = std::env::temp_dir().join(format!(
        "postretro_test_pack_shadowmask_footprint_{}.prl",
        std::process::id()
    ));

    let capture = postretro_test_log_capture::LogCapture::start();
    write_pack_with_lightmap_and_shadowmask(
        &output,
        &lightmap,
        Some(&minimal_direct_sh_volume()),
        Some(&EntityShadowLightsSection {
            light_indices: vec![0],
        }),
        Some(&minimal_direct_sh_delta_volumes()),
        Some(&shadowmask),
    );
    let expected_payload = raw_payload / 2;
    assert_eq!(
        expected_payload,
        (2 * width * height * block_count) as usize
    );
    capture.assert_logged_once(
        log::Level::Info,
        &format!(
            "[Compiler] PRL section footprint: id 42 (ShadowmaskAtlas), {} payload bytes",
            header_and_owner_table + expected_payload
        ),
    );
    let _ = std::fs::remove_file(&output);
}

fn write_pack_with_shadowmask(
    output: &Path,
    direct_sh_volume: Option<&DirectShVolumeSection>,
    entity_shadow_lights: Option<&EntityShadowLightsSection>,
    direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
    shadowmask_atlas: Option<&ShadowmaskAtlasSection>,
) {
    write_pack_with_lightmap_and_shadowmask(
        output,
        &lightmap_with_blocks(&[(4, 4)]),
        direct_sh_volume,
        entity_shadow_lights,
        direct_sh_delta_volumes,
        shadowmask_atlas,
    );
}

fn write_pack_with_lightmap_and_shadowmask(
    output: &Path,
    lightmap: &LightmapSection,
    direct_sh_volume: Option<&DirectShVolumeSection>,
    entity_shadow_lights: Option<&EntityShadowLightsSection>,
    direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
    shadowmask_atlas: Option<&ShadowmaskAtlasSection>,
) {
    try_pack_with_geometry(
        output,
        &sample_geo_result(),
        lightmap,
        direct_sh_volume,
        entity_shadow_lights,
        direct_sh_delta_volumes,
        shadowmask_atlas,
    )
    .expect("pack should succeed");
}

fn try_pack_with_geometry(
    output: &Path,
    geo_result: &GeometryResult,
    lightmap: &LightmapSection,
    direct_sh_volume: Option<&DirectShVolumeSection>,
    entity_shadow_lights: Option<&EntityShadowLightsSection>,
    direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
    shadowmask_atlas: Option<&ShadowmaskAtlasSection>,
) -> anyhow::Result<()> {
    let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
    pack_and_write_portals(
        output,
        geo_result,
        &texture_cache_keys,
        &sample_leaves(),
        &sample_tree(),
        &PortalsSection {
            vertices: vec![],
            portals: vec![],
        },
        &HashSet::new(),
        &sample_bvh(),
        &[],
        &empty_alpha_lights(),
        &empty_light_influence(),
        &minimal_sh_volume(),
        direct_sh_volume,
        entity_shadow_lights,
        direct_sh_delta_volumes,
        shadowmask_atlas,
        lightmap,
        &placeholder_chunk_light_list(),
        None,
        None,
        None,
        None,
        None,
        None,
        &FogVolumesSection::default(),
        None,
        None,
        None,
        None,
        None,
        Some(&sample_cell_draw_index_section()),
        None,
        None,
    )
}

// The runtime reaches a face's vertices through its one BVH leaf, so a
// level with id 42 refuses a face with no triangle.
#[test]
fn pack_refuses_shadowmask_owners_when_a_face_has_no_triangle() {
    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let mut geo = sample_geo_result();
    geo.face_index_ranges[0].index_count = 0;
    let error = try_pack_with_geometry(
        &dir.join("test_pack_shadowmask_empty_face.prl"),
        &geo,
        &lightmap_with_blocks(&[(4, 4)]),
        None,
        None,
        None,
        Some(&minimal_shadowmask_atlas()),
    )
    .expect_err("a face with no triangle must refuse id 42");
    assert!(error.to_string().contains("but face 0 has none"), "{error}");
}

// The loader rejects an owner table whose length differs from id 17's face
// count or whose entries name no static spec light, so pack refuses to
// write either.
#[test]
fn pack_refuses_an_owner_table_the_loader_would_reject() {
    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let lightmap = lightmap_with_blocks(&[(4, 4)]);
    let pack = |name: &str, shadowmask: &ShadowmaskAtlasSection| {
        try_pack_with_geometry(
            &dir.join(name),
            &sample_geo_result(),
            &lightmap,
            None,
            None,
            None,
            Some(shadowmask),
        )
    };

    let mut extra_entry = shadowmask_for(&lightmap);
    extra_entry
        .owners
        .push(postretro_level_format::shadowmask_atlas::NO_FACE_OWNERS);
    let error = pack("test_pack_shadowmask_owner_count.prl", &extra_entry)
        .expect_err("an owner entry per face, no more, must be enforced");
    assert!(
        error
            .to_string()
            .contains("owner-entry count is 2 but Geometry's face count is 1"),
        "{error}"
    );

    // The fixture's AlphaLights is empty, so no owner index names a light.
    let mut unknown_owner = shadowmask_for(&lightmap);
    unknown_owner.owners[0][0] = 0;
    let error = pack("test_pack_shadowmask_owner_index.prl", &unknown_owner)
        .expect_err("an owner past the static spec-light count must be refused");
    assert!(
        error
            .to_string()
            .contains("ShadowmaskAtlas owner table is invalid"),
        "{error}"
    );
    let _ = std::fs::remove_file(dir.join("test_pack_shadowmask_owner_count.prl"));
    let _ = std::fs::remove_file(dir.join("test_pack_shadowmask_owner_index.prl"));
}

// Id 42 carries per-face owners and is written whatever ids 40 and 41 hold.
#[test]
fn pack_write_emits_shadowmask_whatever_the_entity_shadow_sections_hold() {
    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let direct = minimal_direct_sh_volume();
    let selected = EntityShadowLightsSection {
        light_indices: vec![0],
    };
    let delta = minimal_direct_sh_delta_volumes();
    let shadowmask = minimal_shadowmask_atlas();

    let output_valid = dir.join("test_pack_shadowmask_valid.prl");
    write_pack_with_shadowmask(
        &output_valid,
        Some(&direct),
        Some(&selected),
        Some(&delta),
        Some(&shadowmask),
    );
    let data = std::fs::read(&output_valid).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::ShadowmaskAtlas as u32)
            .is_some()
    );

    let output_no_delta = dir.join("test_pack_shadowmask_no_delta.prl");
    write_pack_with_shadowmask(
        &output_no_delta,
        Some(&direct),
        None,
        None,
        Some(&shadowmask),
    );
    let data = std::fs::read(&output_no_delta).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(
        meta.find_section(SectionId::ShadowmaskAtlas as u32)
            .is_some()
    );
    assert!(
        meta.find_section(SectionId::EntityShadowLights as u32)
            .is_none()
    );

    let _ = std::fs::remove_file(&output_valid);
    let _ = std::fs::remove_file(&output_no_delta);
}

#[test]
fn pack_write_omits_entity_shadow_sections_for_malformed_direct_delta_csr() {
    fn write_with_delta(output: &Path, delta: &DirectShDeltaVolumesSection) {
        let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
        let direct = minimal_direct_sh_volume();
        let selected = EntityShadowLightsSection {
            light_indices: vec![0],
        };
        pack_and_write_portals(
            output,
            &sample_geo_result(),
            &texture_cache_keys,
            &sample_leaves(),
            &sample_tree(),
            &PortalsSection {
                vertices: vec![],
                portals: vec![],
            },
            &HashSet::new(),
            &sample_bvh(),
            &[],
            &empty_alpha_lights(),
            &empty_light_influence(),
            &minimal_sh_volume(),
            Some(&direct),
            Some(&selected),
            Some(delta),
            None,
            &placeholder_lightmap(),
            &placeholder_chunk_light_list(),
            None,
            None,
            None,
            None,
            None,
            None,
            &FogVolumesSection::default(),
            None,
            None,
            None,
            None,
            None,
            Some(&sample_cell_draw_index_section()),
            None,
            None,
        )
        .expect("pack should succeed");
    }

    fn assert_shadow_sections_omitted(output: &Path) {
        let data = std::fs::read(output).expect("should read output file");
        let mut cursor = Cursor::new(&data);
        let meta = read_container(&mut cursor).expect("should read container");
        assert!(
            meta.find_section(SectionId::EntityShadowLights as u32)
                .is_none()
        );
        assert!(
            meta.find_section(SectionId::DirectShDeltaVolumes as u32)
                .is_none()
        );
    }

    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let base_delta = minimal_direct_sh_delta_volumes();

    let cases = [
        ("bad_offset_len", {
            let mut delta = base_delta.clone();
            delta.affinity_offsets = vec![0];
            delta
        }),
        ("bad_first_offset", {
            let mut delta = base_delta.clone();
            delta.affinity_offsets = vec![1, 1];
            delta
        }),
        ("bad_trailing_offset", {
            let mut delta = base_delta.clone();
            delta.affinity_offsets = vec![0, 2];
            delta
        }),
        ("bad_subblock_len", {
            let mut delta = base_delta.clone();
            delta.delta_subblocks.pop();
            delta
        }),
    ];

    for (name, delta) in cases {
        let output = dir.join(format!("test_pack_direct_delta_{name}.prl"));
        write_with_delta(&output, &delta);
        assert_shadow_sections_omitted(&output);
        let _ = std::fs::remove_file(&output);
    }
}

#[test]
fn pack_write_rejects_missing_cell_draw_index_for_non_empty_bvh() {
    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let output = dir.join("test_pack_missing_cell_draw_index.prl");

    let geo_result = sample_geo_result();
    let leaves = sample_leaves();
    let portals = PortalsSection {
        vertices: vec![],
        portals: vec![],
    };
    let bvh = sample_bvh();
    let alpha_lights = empty_alpha_lights();
    let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();

    let result = pack_and_write_portals(
        &output,
        &geo_result,
        &texture_cache_keys,
        &leaves,
        &sample_tree(),
        &portals,
        &HashSet::new(),
        &bvh,
        &[],
        &alpha_lights,
        &empty_light_influence(),
        &empty_sh_volume(),
        None,
        None,
        None,
        None,
        &placeholder_lightmap(),
        &placeholder_chunk_light_list(),
        None,
        None,
        None,
        None,
        None,
        None,
        &FogVolumesSection::default(),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    );

    let msg = result.expect_err("non-empty BVH without CellDrawIndex must fail");
    assert!(
        msg.to_string()
            .contains("CellDrawIndex section is required"),
        "got: {msg}"
    );
    let _ = std::fs::remove_file(&output);
}

#[test]
fn pack_write_allows_empty_bvh_without_cell_draw_index() {
    let dir = std::env::temp_dir().join("postretro_test_pack");
    let _ = std::fs::create_dir_all(&dir);
    let output = dir.join("test_pack_empty_bvh_no_cell_draw_index.prl");

    let geo_result = empty_geo_result();
    let leaves = empty_draw_leaves();
    let portals = PortalsSection {
        vertices: vec![],
        portals: vec![],
    };
    let bvh = empty_bvh();
    let alpha_lights = empty_alpha_lights();
    let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();

    pack_and_write_portals(
        &output,
        &geo_result,
        &texture_cache_keys,
        &leaves,
        &sample_tree(),
        &portals,
        &HashSet::new(),
        &bvh,
        &[],
        &alpha_lights,
        &empty_light_influence(),
        &empty_sh_volume(),
        None,
        None,
        None,
        None,
        &placeholder_lightmap(),
        &placeholder_chunk_light_list(),
        None,
        None,
        None,
        None,
        None,
        None,
        &FogVolumesSection::default(),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .expect("empty BVH may omit CellDrawIndex");

    let data = std::fs::read(&output).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");
    assert!(meta.find_section(SectionId::Bvh as u32).is_some());
    assert!(meta.find_section(SectionId::CellDrawIndex as u32).is_none());
    let _ = std::fs::remove_file(&output);
}

#[test]
fn pack_write_rejects_nonexistent_directory() {
    let output = Path::new("/nonexistent/deeply/nested/dir/test.prl");
    let geo_result = sample_geo_result();
    let leaves = sample_leaves();
    let portals = PortalsSection {
        vertices: vec![],
        portals: vec![],
    };
    let bvh = sample_bvh();
    let alpha_lights = empty_alpha_lights();
    let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();

    let result = pack_and_write_portals(
        output,
        &geo_result,
        &texture_cache_keys,
        &leaves,
        &sample_tree(),
        &portals,
        &HashSet::new(),
        &bvh,
        &[],
        &alpha_lights,
        &empty_light_influence(),
        &empty_sh_volume(),
        None,
        None,
        None,
        None,
        &placeholder_lightmap(),
        &placeholder_chunk_light_list(),
        None,
        None,
        None,
        None,
        None,
        None,
        &FogVolumesSection::default(),
        None,
        None,
        None,
        None,
        None,
        Some(&sample_cell_draw_index_section()),
        None,
        None,
    );
    assert!(result.is_err());
    let msg = result.unwrap_err().to_string();
    assert!(
        msg.contains("output directory does not exist"),
        "expected directory error, got: {msg}"
    );
}

#[test]
fn full_pipeline_portal_mode_produces_valid_prl() {
    let map_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("content/dev/maps/campaign-test.map");

    let map_data = crate::parse::parse_map_file(&map_path, crate::map_format::MapFormat::IdTech2)
        .expect("campaign-test.map should parse");
    // The production partition: runtime cells and the portals between them.
    let shipped = crate::pipeline::runtime_cells::ShippedCells::build(
        &map_data.brush_volumes,
        &map_data.kinematic_movers,
    )
    .expect("occluder partition should succeed");
    let result = &shipped.partition.result;
    let cell_tree = &shipped.runtime.cells.tree;
    let exterior = &shipped.runtime.cells.exterior_cells;
    let generated_portals = &shipped.runtime.portals;

    let geo_result = crate::geometry::extract_geometry(&result.faces, cell_tree, exterior);
    let vis_result = crate::visibility::encode_vis(cell_tree, exterior);

    let (bvh, primitives, bvh_section) =
        crate::bvh_build::build_bvh(&geo_result).expect("bvh build should succeed");

    let static_lights = crate::light_namespaces::StaticBakedLights::from_lights(&map_data.lights);
    let animated_lights =
        crate::light_namespaces::AnimatedBakedLights::from_lights(&map_data.lights);
    let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&map_data.lights);
    let sh_inputs = crate::sh_bake::ShBakeCtx {
        bounce_materials: None,
        bvh: &bvh,
        primitives: &primitives,
        geometry: &geo_result,
        tree: cell_tree,
        exterior_leaves: exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: map_data.lights.len(),
    };
    let sh_volume = crate::sh_bake::bake_sh_volume(
        &sh_inputs,
        &crate::sh_bake::ShConfig { probe_spacing: 4.0 },
    );

    let portals_section = encode_portals(generated_portals).unwrap();

    let dir = std::env::temp_dir().join("postretro_test_pipeline");
    let _ = std::fs::create_dir_all(&dir);
    let output = dir.join("test_pipeline_portals.prl");

    let alpha_lights = encode_alpha_lights(&alpha_ns, cell_tree);
    let light_influence = encode_light_influence(&alpha_ns);
    let texture_cache_keys: HashMap<String, [u8; 32]> = HashMap::new();
    let cell_draw_index_section = crate::cell_draw_index_bake::bake_cell_draw_index(
        &bvh_section.leaves,
        &vis_result.leaves_section.leaves,
    );
    pack_and_write_portals(
        &output,
        &geo_result,
        &texture_cache_keys,
        &vis_result.leaves_section,
        cell_tree,
        &portals_section,
        exterior,
        &bvh_section,
        &[],
        &alpha_lights,
        &light_influence,
        &sh_volume,
        None,
        None,
        None,
        None,
        &placeholder_lightmap(),
        &placeholder_chunk_light_list(),
        None,
        None,
        None,
        None,
        None,
        None,
        &FogVolumesSection::default(),
        None,
        None,
        None,
        None,
        None,
        cell_draw_index_section.as_ref(),
        None,
        None,
    )
    .expect("full pipeline portal pack should succeed");

    let data = std::fs::read(&output).expect("should read output file");
    let mut cursor = Cursor::new(&data);
    let meta = read_container(&mut cursor).expect("should read container");

    // Baseline modern sections plus always-emitted FogVolumes,
    // EnvironmentVolumes, Emissive and SurfaceClass, required
    // CellDrawIndex, and ProbeDepthTiles beside id 34.
    assert_eq!(meta.header.section_count, 19);
    assert!(meta.find_section(SectionId::SurfaceClass as u32).is_some());
    assert!(
        meta.find_section(SectionId::EnvironmentVolumes as u32)
            .is_some()
    );
    assert!(
        meta.find_section(SectionId::ClusterDirectory as u32)
            .is_some()
    );
    assert!(meta.find_section(SectionId::Geometry as u32).is_some());
    assert!(meta.find_section(SectionId::TextureNames as u32).is_some());
    assert!(
        meta.find_section(SectionId::TextureCacheKeys as u32)
            .is_some()
    );
    assert!(meta.find_section(SectionId::Portals as u32).is_some());
    assert!(meta.find_section(SectionId::Bvh as u32).is_some());
    assert!(meta.find_section(SectionId::CellDrawIndex as u32).is_some());
    assert!(meta.find_section(SectionId::AlphaLights as u32).is_some());
    assert!(
        meta.find_section(SectionId::LightInfluence as u32)
            .is_some()
    );
    assert!(
        meta.find_section(SectionId::OctahedralShVolume as u32)
            .is_some()
    );
    assert!(meta.find_section(SectionId::Lightmap as u32).is_some());
    assert!(meta.find_section(SectionId::BspNodes as u32).is_none());
    assert!(meta.find_section(SectionId::BspLeaves as u32).is_none());
    assert!(meta.find_section(SectionId::Cells as u32).is_some());
    assert!(meta.find_section(SectionId::CellLocator as u32).is_some());
    assert!(meta.find_section(SectionId::FogVolumes as u32).is_some());

    let _ = std::fs::remove_file(&output);
}

// Regression: the closet fixture's compiler-generated portal ids were never
// exercised across PRL packing and runtime loading, so portal-order drift
// could silently make a closed door block the wrong portal. Built on the
// production partition, whose door splitters bound the doorway in the
// occluder tier: the closet's walls stay exempt.
#[test]
fn closet_reveal_compiler_loader_portal_ids_block_and_restore_interior() {
    use glam::Vec3;
    use postretro_visibility::VisibleCells;

    let map_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .expect("workspace root")
        .join("content/dev/maps/closet-reveal.map");
    let map_data = crate::parse::parse_map_file(&map_path, crate::map_format::MapFormat::IdTech2)
        .expect("closet-reveal.map should parse");
    // The production partition: occluder tier, door splitters and the
    // runtime cells and portals every later stage reads.
    let shipped = crate::pipeline::runtime_cells::ShippedCells::build(
        &map_data.brush_volumes,
        &map_data.kinematic_movers,
    )
    .expect("occluder partition should succeed");
    let result = &shipped.partition.result;
    let cell_tree = &shipped.runtime.cells.tree;
    let exterior = &shipped.runtime.cells.exterior_cells;
    let generated_portals = &shipped.runtime.portals;
    let vis_result = crate::visibility::encode_vis(cell_tree, exterior);
    let mut geo_result = crate::geometry::extract_geometry(&result.faces, cell_tree, exterior);
    let kinematic_geometry = crate::kinematic_geometry::encode_kinematic_geometry_section(
        &map_data.kinematic_movers,
        &Default::default(),
        &map_data.kinematic_waypoints,
        &[],
        generated_portals,
        &mut geo_result.texture_names,
    )
    .expect("closet fixture should emit kinematic geometry");
    let (_, _, bvh_section) =
        crate::bvh_build::build_bvh(&geo_result).expect("BVH build should succeed");
    let cell_draw_index_section = crate::cell_draw_index_bake::bake_cell_draw_index(
        &bvh_section.leaves,
        &vis_result.leaves_section.leaves,
    );
    let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&map_data.lights);
    let alpha_lights = encode_alpha_lights(&alpha_ns, cell_tree);
    let light_influence = encode_light_influence(&alpha_ns);
    let map_entities = encode_map_entities(&map_data.map_entities);
    let portals = encode_portals(generated_portals).unwrap();
    let texture_cache_keys = HashMap::new();

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock should follow Unix epoch")
        .as_nanos();
    let output = std::env::temp_dir().join(format!(
        "postretro-closet-reveal-{}-{unique}.prl",
        std::process::id()
    ));
    // Lighting is unrelated to this seam. Existing valid placeholders keep
    // the regression on the production geometry/portal/pack/load path
    // without turning it into a cold-bake test.
    pack_and_write_portals(
        &output,
        &geo_result,
        &texture_cache_keys,
        &vis_result.leaves_section,
        cell_tree,
        &portals,
        exterior,
        &bvh_section,
        &[],
        &alpha_lights,
        &light_influence,
        &empty_sh_volume(),
        None,
        None,
        None,
        None,
        &placeholder_lightmap(),
        &placeholder_chunk_light_list(),
        None,
        None,
        None,
        None,
        None,
        map_entities.as_ref(),
        &FogVolumesSection::default(),
        None,
        None,
        None,
        Some(&kinematic_geometry),
        None,
        cell_draw_index_section.as_ref(),
        None,
        None,
    )
    .expect("closet fixture should pack into a loader-valid PRL");

    let world = postretro_level_loader::load_prl(
        output
            .to_str()
            .expect("temporary PRL path should be valid UTF-8"),
    )
    .expect("production loader should read the compiled closet PRL");
    std::fs::remove_file(&output).expect("temporary closet PRL should be removable");

    let mover = world
        .kinematic_geometry
        .movers
        .iter()
        .find(|mover| mover.name == "closet_door")
        .expect("loaded closet door mover");
    assert!(
        !mover.sealed_portal_ids.is_empty(),
        "the production compiler must associate the closed closet door with a portal"
    );
    assert!(
        mover
            .sealed_portal_ids
            .iter()
            .all(|&portal_id| (portal_id as usize) < world.portals.len()),
        "every loaded association must index the loaded portal array"
    );

    // The camera stands at eye height over the spawn: the spawn origin
    // lies on the floor plane, which the tree may file with the floor.
    let player_position = Vec3::from(
        world
            .map_entities
            .iter()
            .find(|entity| entity.classname == "player_spawn")
            .expect("loaded player spawn")
            .origin,
    ) + Vec3::Y * 1.5;
    let closet_position = Vec3::from(
        world
            .map_entities
            .iter()
            .find(|entity| entity.classname == "reference_enemy")
            .expect("loaded closet enemy")
            .origin,
    );
    let player_cell = world.locate_cell(player_position) as u32;
    let closet_cell = world.locate_cell(closet_position) as u32;
    assert_ne!(
        player_cell, closet_cell,
        "fixture must straddle the closet door"
    );

    let view_direction = (closet_position - player_position).normalize();
    let view = glam::camera::rh::view::look_at_mat4(
        player_position,
        player_position + view_direction,
        Vec3::Y,
    );
    let view_proj =
        glam::camera::rh::proj::directx::perspective(std::f32::consts::FRAC_PI_2, 1.0, 0.01, 100.0)
            * view;
    let visible_ids = |blocked_portals: &[bool]| {
        let (result, _) = postretro_visibility::determine_visible_cells(
            player_position,
            view_proj,
            &world,
            blocked_portals,
            false,
            &mut postretro_visibility::PortalWalkScratch::new(),
            postretro_visibility::TimingGate::OFF,
        );
        match result.visible_cells {
            VisibleCells::Culled(ids) => ids,
            VisibleCells::DrawAll => panic!("closet fixture must use portal visibility"),
        }
    };

    let open_visible = visible_ids(&[]);
    assert!(
        open_visible.contains(&closet_cell),
        "the loaded closet interior must be visible through the unblocked portal"
    );

    let mut blocked_portals = vec![false; world.portals.len()];
    for &portal_id in &mover.sealed_portal_ids {
        blocked_portals[portal_id as usize] = true;
    }
    let closed_visible = visible_ids(&blocked_portals);
    assert!(
        closed_visible.contains(&player_cell),
        "blocking the closet door must retain the camera cell"
    );
    assert!(
        !closed_visible.contains(&closet_cell),
        "blocking compiler-associated portal ids must hide the loaded closet interior"
    );
}

/// A curated set of small fixture maps must compile end-to-end and emit an
/// SH volume section. The bake uses a coarse spacing (4 m) to keep test
/// time bounded — the probe count is a design parameter, not what this test
/// is exercising.
///
/// This is a fixture smoke test, not full-map coverage. The large perf/stress
/// maps (`stress-warren*`, `campaign-test`, `occlusion-test`) are deliberately
/// absent: they stress the runtime, and baking them here costs minutes
/// without adding SH-bake coverage these small maps don't already give.
#[test]
fn small_fixture_maps_compile_with_sh_section() {
    // Small fixtures that exercise the SH bake quickly. Add new small maps
    // here as needed; do NOT add perf/stress maps — their bake time would
    // dominate this smoke test.
    const FIXTURE_MAPS: &[&str] = &[
        "combat-demo.map",
        "gate-heavily-lit.map",
        "soft_shadow_test.map",
        "anim-demo.map",
        "test_animated_weight_maps_single.map",
        "test_animated_weight_maps_mixed.map",
        "test_animated_weight_maps_cap.map",
        "test_animated_weight_maps_occluded.map",
    ];

    let maps_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .join("content/dev/maps");

    for map_name in FIXTURE_MAPS {
        let path = maps_dir.join(map_name);
        assert!(
            path.exists(),
            "fixture map {} is missing; update FIXTURE_MAPS",
            path.display()
        );
        let map_data = crate::parse::parse_map_file(&path, crate::map_format::MapFormat::IdTech2)
            .unwrap_or_else(|e| panic!("failed to parse {}: {e}", path.display()));
        let shipped = crate::pipeline::runtime_cells::ShippedCells::build(
            &map_data.brush_volumes,
            &map_data.kinematic_movers,
        )
        .unwrap_or_else(|e| panic!("failed to partition {}: {e}", path.display()));
        let cell_tree = &shipped.runtime.cells.tree;
        let exterior = &shipped.runtime.cells.exterior_cells;
        let geo_result =
            crate::geometry::extract_geometry(&shipped.partition.result.faces, cell_tree, exterior);
        let (bvh, primitives, _) = crate::bvh_build::build_bvh(&geo_result)
            .unwrap_or_else(|e| panic!("bvh build failed on {}: {e}", path.display()));

        let static_lights =
            crate::light_namespaces::StaticBakedLights::from_lights(&map_data.lights);
        let animated_lights =
            crate::light_namespaces::AnimatedBakedLights::from_lights(&map_data.lights);
        let sh_inputs = crate::sh_bake::ShBakeCtx {
            bounce_materials: None,
            bvh: &bvh,
            primitives: &primitives,
            geometry: &geo_result,
            tree: cell_tree,
            exterior_leaves: exterior,
            static_lights: &static_lights,
            animated_lights: &animated_lights,
            total_light_count: map_data.lights.len(),
        };
        let section = crate::sh_bake::bake_sh_volume(
            &sh_inputs,
            &crate::sh_bake::ShConfig { probe_spacing: 4.0 },
        );

        // Every real test map has geometry, so the grid must have at
        // least 1 probe along each axis, and the section must round-trip.
        let dims = section.grid_dimensions;
        assert!(
            dims[0] > 0 && dims[1] > 0 && dims[2] > 0,
            "{} produced an empty SH grid",
            path.display()
        );
        let bytes = section.to_bytes();
        let restored =
            postretro_level_format::sh_volume::OctahedralShVolumeSection::from_bytes(&bytes)
                .unwrap_or_else(|e| {
                    panic!("sh volume round-trip failed for {}: {e}", path.display())
                });
        assert_eq!(section, restored);
    }
}

#[test]
fn encode_light_influence_derives_correct_bounds() {
    use crate::map_data::{FalloffModel, LightType, MapLight};
    use glam::DVec3;

    let lights = vec![
        MapLight {
            origin: DVec3::new(10.0, 20.0, 30.0),
            carrier: String::new(),
            light_type: LightType::Point,
            intensity: 1.0,
            color: [1.0, 1.0, 1.0],
            falloff_model: FalloffModel::InverseSquared,
            falloff_range: 50.0,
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
            shadow_type: crate::map_data::ShadowType::StaticLightMap,
            area: None,
        },
        MapLight {
            origin: DVec3::new(-4.0, 1.0, 0.5),
            carrier: String::new(),
            light_type: LightType::Spot,
            intensity: 1.5,
            color: [1.0, 0.8, 0.6],
            falloff_model: FalloffModel::Linear,
            falloff_range: 25.0,
            light_size: 0.0,
            angular_diameter: 0.0,
            cone_angle_inner: Some(0.5),
            cone_angle_outer: Some(0.8),
            cone_direction: Some([0.0, -1.0, 0.0]),
            animation: None,
            bake_only: false,
            is_dynamic: false,
            casts_entity_shadows: false,
            is_animated: false,
            tags: vec![],
            shadow_type: crate::map_data::ShadowType::StaticLightMap,
            area: None,
        },
        MapLight {
            origin: DVec3::new(0.0, 100.0, 0.0),
            carrier: String::new(),
            light_type: LightType::Directional,
            intensity: 0.9,
            color: [0.9, 0.95, 1.0],
            falloff_model: FalloffModel::Linear,
            falloff_range: 0.0,
            light_size: 0.0,
            angular_diameter: 0.0,
            cone_angle_inner: None,
            cone_angle_outer: None,
            cone_direction: Some([0.0, -1.0, 0.0]),
            animation: None,
            bake_only: false,
            is_dynamic: false,
            casts_entity_shadows: false,
            is_animated: false,
            tags: vec![],
            shadow_type: crate::map_data::ShadowType::StaticLightMap,
            area: None,
        },
    ];

    let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&lights);
    let section = encode_light_influence(&alpha_ns);
    assert_eq!(section.records.len(), 3);

    // Point: center = position (f64→f32), radius = falloff_range.
    assert_eq!(section.records[0].center, [10.0, 20.0, 30.0]);
    assert_eq!(section.records[0].radius, 50.0);

    // Spot: same derivation as Point.
    assert_eq!(section.records[1].center, [-4.0, 1.0, 0.5]);
    assert_eq!(section.records[1].radius, 25.0);

    // Directional: center zeroed, radius = f32::MAX sentinel.
    assert_eq!(section.records[2].center, [0.0, 0.0, 0.0]);
    assert_eq!(section.records[2].radius, f32::MAX);
}

#[test]
fn encode_alpha_lights_assigns_leaf_indices_and_flags_solid_leaf_lights() {
    use crate::map_data::{FalloffModel, LightType, MapLight};
    use crate::partition::{Aabb, BspChild, BspLeaf, BspNode, BspTree};
    use glam::DVec3;

    // Trivial tree: split on X = 0; back leaf (0) is empty, front leaf (1)
    // is solid. A light at +X lands in the solid leaf (sentinel); a light
    // at -X lands in the empty leaf (real index).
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
                face_indices: vec![],
                bounds: Aabb::empty(),
                is_solid: false,
                defining_planes: Vec::new(),
            },
            BspLeaf {
                face_indices: vec![],
                bounds: Aabb::empty(),
                is_solid: true,
                defining_planes: Vec::new(),
            },
        ],
    };

    let mk = |origin: DVec3| MapLight {
        origin,
        carrier: String::new(),
        light_type: LightType::Point,
        intensity: 1.0,
        color: [1.0, 1.0, 1.0],
        falloff_model: FalloffModel::Linear,
        falloff_range: 10.0,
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
        shadow_type: crate::map_data::ShadowType::StaticLightMap,
        area: None,
    };

    let lights = vec![
        mk(DVec3::new(-5.0, 0.0, 0.0)),
        mk(DVec3::new(5.0, 0.0, 0.0)),
    ];

    let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&lights);
    let capture = postretro_test_log_capture::LogCapture::start();
    let section = encode_alpha_lights(&alpha_ns, &tree);
    assert_eq!(section.lights.len(), 2);
    assert_eq!(section.lights[0].leaf_index, 0);
    assert_eq!(
        section.lights[1].leaf_index,
        postretro_level_format::alpha_lights::ALPHA_LIGHT_LEAF_UNASSIGNED
    );
    capture.assert_logged_once(
        log::Level::Warn,
        "light 1 at origin (5.000, 0.000, 0.000) is inside a solid leaf",
    );
}

// An area light whose centroid sits in solid (inside the pillar its faces
// wrap) is marked unassigned without a warning; one in open space keeps
// its leaf. Its record is the v5 area record: type 3, centroid origin,
// reach as range, InverseSquared, zero cone fields, baked lightmap shadow.
#[test]
fn encode_alpha_lights_marks_an_area_light_in_solid_unassigned_silently() {
    use crate::area_light::test_lights::{area_light, ceiling_panel};
    use crate::partition::{Aabb, BspChild, BspLeaf, BspNode, BspTree};
    use glam::DVec3;
    use postretro_level_format::alpha_lights::{
        ALPHA_LIGHT_LEAF_UNASSIGNED, AlphaFalloffModel, AlphaLightType, AlphaShadowType,
    };

    // Split on X = 0: back leaf (0) open, front leaf (1) solid.
    let leaf = |is_solid| BspLeaf {
        face_indices: vec![],
        bounds: Aabb::empty(),
        is_solid,
        defining_planes: Vec::new(),
    };
    let tree = BspTree {
        nodes: vec![BspNode {
            plane_normal: DVec3::X,
            plane_distance: 0.0,
            front: BspChild::Leaf(1),
            back: BspChild::Leaf(0),
            parent: None,
        }],
        leaves: vec![leaf(false), leaf(true)],
    };
    let in_solid = area_light(
        vec![ceiling_panel([4.0, 6.0], [-1.0, 1.0], 2.0)],
        300.0,
        None,
    );
    let in_open = area_light(
        vec![ceiling_panel([-6.0, -4.0], [-1.0, 1.0], 2.0)],
        300.0,
        Some(7.5),
    );
    let lights = vec![in_solid.clone(), in_open];
    let alpha_ns = crate::light_namespaces::AlphaLightsNs::from_lights(&lights);

    let capture = postretro_test_log_capture::LogCapture::start();
    let section = encode_alpha_lights(&alpha_ns, &tree);
    capture.assert_not_logged(log::Level::Warn, "inside a solid leaf");

    assert_eq!(section.lights[0].leaf_index, ALPHA_LIGHT_LEAF_UNASSIGNED);
    assert_eq!(section.lights[1].leaf_index, 0);
    let record = &section.lights[0];
    assert_eq!(record.light_type, AlphaLightType::Area);
    assert_eq!(
        record.origin,
        [in_solid.origin.x, in_solid.origin.y, in_solid.origin.z]
    );
    assert_eq!(record.falloff_range, in_solid.falloff_range);
    assert_eq!(record.falloff_model, AlphaFalloffModel::InverseSquared);
    assert_eq!(
        (
            record.cone_angle_inner,
            record.cone_angle_outer,
            record.cone_direction
        ),
        (0.0, 0.0, [0.0; 3])
    );
    assert_eq!(record.shadow_type, AlphaShadowType::StaticLightMap);
    assert!(!record.is_dynamic && !record.casts_entity_shadows);
    assert_eq!(section.lights[1].falloff_range, 7.5);
}
