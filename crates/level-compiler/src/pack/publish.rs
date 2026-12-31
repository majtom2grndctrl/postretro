//! Pack one finished compile: derive the pack-time sections and bounds, plan
//! every section, then write and validate the PRL and report its footprint.
//! See: context/lib/build_pipeline.md §PRL Compilation

use super::*;

/// Pack and publish the PRL; the payload footprint of the sections written.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pack_and_write_portals_with_billboard_scatter_finalized(
    output: &Path,
    geo_result: &GeometryResult,
    texture_cache_keys: &HashMap<String, [u8; 32]>,
    leaves: &BspLeavesSection,
    tree: &BspTree,
    portals: &PortalsSection,
    exterior_leaves: &HashSet<usize>,
    bvh: &BvhSection,
    bvh_chunk_ranges: &[(u32, u32)],
    alpha_lights: &AlphaLightsSection,
    light_influence: &LightInfluenceSection,
    sh_volume: &OctahedralShVolumeSection,
    // ProbeDepthTiles (id 59), written with id 34; header only for no tiles.
    probe_depth_tiles: &ProbeDepthTilesSection,
    direct_sh_volume: Option<&DirectShVolumeSection>,
    entity_shadow_lights: Option<&EntityShadowLightsSection>,
    direct_sh_delta_volumes: Option<&DirectShDeltaVolumesSection>,
    shadowmask_atlas: Option<&ShadowmaskAtlasSection>,
    lightmap: &LightmapSection,
    chunk_light_list: &ChunkLightListSection,
    animated_light_chunks: Option<&AnimatedLightChunksSection>,
    animated_light_weight_maps: Option<&AnimatedLightWeightMapsSection>,
    light_tags: Option<&LightTagsSection>,
    delta_sh_volumes: Option<&DeltaShVolumesSection>,
    data_script: Option<&DataScriptSection>,
    map_entities: Option<&MapEntitySection>,
    fog_volumes: &FogVolumesSection,
    fog_cell_masks: Option<&FogCellMasksSection>,
    // Emissive (id 60), written for every map.
    emissive: &EmissiveSection,
    // AreaGlow (id 62); written only when the map has an area light.
    area_glow: Option<&postretro_level_format::area_glow::AreaGlowSection>,
    // SurfaceClass (id 64), written for every map.
    surface_classes: &SurfaceClassSection,
    // Sky (id 65); written only when a drawn face shows one.
    sky: Option<&postretro_level_format::sky::SkySection>,
    sdf_atlas: Option<&SdfAtlasSection>,
    navmesh: Option<&NavMeshSection>,
    kinematic_geometry: Option<&KinematicGeometrySection>,
    trigger_volumes: Option<&TriggerVolumesSection>,
    environment_volumes: &EnvironmentVolumesSection,
    teleporters: &TeleportersSection,
    // GhostLinks (id 56); written only when non-empty.
    ghost_links: &GhostLinksSection,
    // Seams (id 61); written only when non-empty.
    seams: &SeamsSection,
    // Each seamless seam's cells, for SeamWindows (id 63); written only when
    // non-empty.
    seam_windows: &[SeamWindowCells],
    // BlockingVolumes (id 66); written only when non-empty.
    blocking_volumes: &[BlockingVolumeRecord],
    assemblies: Option<&AssembliesSection>,
    // MoverProbeChannel (id 57), or `None` when no mover changes the probe
    // data.
    mover_probe_channel: Option<&MoverProbeChannelSection>,
    // PushForces (id 53), or `None` when every force is 1.
    push_forces: Option<&PushForcesSection>,
    // ReflectionProbes (id 54), or `None` when no probe was kept.
    reflection_probes: Option<&ReflectionProbesSection>,
    // CellDrawIndex (id 37), or `None` for zero-leaf maps. Emission is
    // independent of portal presence.
    cell_draw_index_section: Option<&CellDrawIndexSection>,
    // CellVisibility (id 46). The section stays optional for old PRLs; current
    // compiler output always provides it.
    cell_visibility_section: Option<&CellVisibilitySection>,
    // CellResidencySet (id 51); `None` when the level has no usable portals.
    cell_residency_set_section: Option<&CellResidencySetSection>,
    animated_direct_sh_delta_volumes: Option<&AnimatedDirectShDeltaVolumesSection>,
    billboard_direct_scatter_volume: Option<&BillboardDirectScatterVolumeSection>,
    animated_billboard_direct_scatter_delta_volumes: Option<
        &AnimatedBillboardDirectScatterDeltaVolumesSection,
    >,
    prebuilt_cluster: Option<(
        FinalizedShPack<'_>,
        &crate::cluster_directory_bake::ClusterDirectoryBake,
    )>,
    // How ids 50 and 51 store their bytes (`--section-codec`).
    section_codec: BlockCodec,
    // `--whole-load-sh`: write the bodies of ids 27/34/35/41/45 even though
    // id 50 carries their payload. Without id 50 they are always written.
    whole_load_sh: bool,
    // Where to read what the seam shares price; `None` prices none.
    asset_roots: Option<LevelAssetRoots<'_>>,
    work: &PackWork<'_>,
) -> anyhow::Result<PrlFootprint> {
    let texture_cache_keys_section = TextureCacheKeysSection {
        keys: geo_result
            .texture_names
            .names
            .iter()
            .map(|name| texture_cache_keys.get(name).copied().unwrap_or([0u8; 32]))
            .collect(),
    };
    let cells_section = encode_cells(leaves, portals, exterior_leaves)?;
    let locator_section = encode_cell_locator(tree)?;
    let bvh_section = bvh_with_chunk_ranges(bvh, bvh_chunk_ranges);
    anyhow::ensure!(
        bvh.leaves.is_empty() || cell_draw_index_section.is_some(),
        "CellDrawIndex section is required when Bvh contains {} leaf/leaves",
        bvh.leaves.len()
    );
    anyhow::ensure!(
        !bvh.leaves.is_empty() || cell_draw_index_section.is_none(),
        "CellDrawIndex section must be omitted when Bvh has no leaves"
    );
    let finalized_sh = match prebuilt_cluster {
        Some((pack, _)) => pack.emission,
        None => FinalizedShEmissionView::new(
            sh_volume,
            direct_sh_volume,
            delta_sh_volumes,
            entity_shadow_lights,
            direct_sh_delta_volumes,
            animated_direct_sh_delta_volumes,
            billboard_direct_scatter_volume,
            animated_billboard_direct_scatter_delta_volumes,
            mover_probe_channel,
        )?,
    };
    // Keep the pre-BC6H packed sources borrowed through descriptor planning and
    // staged emission. Id 50 gathers and independently re-encodes its isolated
    // cells from these sources; the established legacy bodies still use only
    // `finalized_sh` below.
    let finalized_sh_sources = prebuilt_cluster.map(|(pack, _)| pack.sources);
    let direct_sh_volume = finalized_sh.direct;
    let delta_sh_volumes = finalized_sh.delta;
    let entity_shadow_lights = finalized_sh.shadow_selection;
    let direct_sh_delta_volumes = finalized_sh.direct_delta;
    let animated_direct_sh_delta_volumes = finalized_sh.animated_direct_delta;
    let billboard_direct_scatter_volume = finalized_sh.billboard;
    let animated_billboard_direct_scatter_delta_volumes = finalized_sh.animated_billboard_delta;
    let owned_cluster_bake;
    // The standalone pack helper has no parsed MapData or generated portal
    // geometry. Its historical/default path must therefore remain explicitly
    // no-hint; the production pipeline resolves authored hints before it calls
    // this packer with a prebuilt directory.
    let empty_streaming_hints = crate::streaming_hints::ResolvedStreamingHints::default();
    let cluster_bake = match prebuilt_cluster {
        Some((_, bake)) => bake,
        None => {
            owned_cluster_bake = crate::cluster_directory_bake::bake_cluster_directory(
                &cells_section,
                portals,
                &bvh_section,
                &locator_section,
                finalized_sh,
                &empty_streaming_hints,
            )?;
            &owned_cluster_bake
        }
    };
    let cluster_payload = match finalized_sh_sources {
        Some(sources) => Some(cluster_sh_payloads::build_cluster_payload_spool(
            output,
            &cluster_bake.directory,
            finalized_sh,
            sources,
            section_codec,
            work,
        )?),
        // The legacy public pack helper has no borrowed pre-BC6H source to
        // gather from. It remains behavior-compatible; the production pipeline
        // always supplies the finalized pack and therefore emits id 50.
        None => None,
    };
    let mover_direct_records =
        mover_probe_channel.map_or(&[][..], |channel| channel.direct_records.as_slice());
    let sh_bound = resolve_sh_mandatory_bound(ShMandatoryBoundInputs {
        directory: &cluster_bake.directory,
        cells: &cells_section,
        residency: cell_residency_set_section,
        emission: finalized_sh,
        mover_direct_records,
        demand: cluster_payload
            .as_ref()
            .map(cluster_sh_payloads::ClusterPayloadSpool::storage_demand),
        windows: seam_windows,
    })?;
    let lightmap_pool = resolve_lightmap_pool_bound(LightmapPoolBoundInputs {
        lightmap,
        shadowmask: shadowmask_atlas,
        cells: &cells_section,
        directory: &cluster_bake.directory,
        residency: cell_residency_set_section,
        windows: seam_windows,
        governor: work.governor,
    })?;
    let (window_bounds, settle_clusters): (Vec<_>, Vec<_>) = sh_bound
        .windows
        .into_iter()
        .map(|window| (window.bound, window.settle_clusters))
        .unzip();
    let seam_windows_section = seam_windows_section(SeamWindowsInputs {
        windows: seam_windows,
        sh_bounds: window_bounds,
        lightmap_layers: lightmap_pool.windows,
        seams,
        cell_count: cells_section.cells.len(),
        level_bound: &sh_bound.entries,
    })?;
    let seam_share = match (&seam_windows_section, asset_roots) {
        (Some(windows), Some(mut assets)) => resolve_seam_share(
            SeamShareInputs {
                windows,
                seams,
                emission: finalized_sh,
                sh_pool: cluster_payload.as_ref().map(|payload| StreamedShPool {
                    demand: payload.storage_demand(),
                    level_bound: &sh_bound.entries,
                    directory: &cluster_bake.directory,
                    settle_clusters: &settle_clusters,
                    mover_direct_records,
                }),
                cells: &cells_section,
                portals,
                lightmap,
                shadowmask: shadowmask_atlas,
                lightmap_streams: cell_residency_set_section.is_some(),
                load: LevelLoad {
                    geometry: (&geo_result.geometry).into(),
                    bvh: (&bvh_section).into(),
                    movers: kinematic_geometry.map_or_else(MeshLoad::default, MeshLoad::from),
                    world_textures: geo_result.texture_names.names.len(),
                    texture_keys: Some(&texture_cache_keys_section),
                    sky,
                    models: LevelModels::Placed(
                        map_entities.map_or(&[], |section| &section.entries),
                    ),
                    sh: None,
                    probe_depth_tiles: Some(probe_depth_tiles),
                    billboard_scatter: billboard_direct_scatter_volume,
                    animated_billboard_scatter: animated_billboard_direct_scatter_delta_volumes,
                    lightmap: None,
                    animated_lightmap: animated_light_weight_maps,
                    sdf_atlas,
                    reflection_probes,
                },
            },
            &mut assets,
        )?,
        _ => Default::default(),
    };
    log::info!(
        "[Compiler] SH cluster directory: {} clusters, {} ranges, {} active affinity cells, {} covering references, max {} adaptive nodes visited/cluster, {} bytes, <= {} bytes construction metadata, {:.3} ms",
        cluster_bake.stats.cluster_count,
        cluster_bake.stats.range_count,
        cluster_bake.stats.active_affinity_cells,
        cluster_bake.stats.covering_references,
        cluster_bake.stats.maximum_visited_nodes_per_cluster,
        cluster_bake.stats.directory_bytes,
        cluster_bake.stats.construction_metadata_bytes,
        cluster_bake.stats.elapsed.as_secs_f64() * 1000.0,
    );
    let chunk_memo = cluster_payload
        .as_ref()
        .map(cluster_sh_payloads::ClusterPayloadSpool::memo)
        .unwrap_or_default();
    let sections = build_finalized_section_plan(FinalizedSectionPlanInputs {
        geo_result,
        texture_cache_keys: &texture_cache_keys_section,
        cells: &cells_section,
        locator: &locator_section,
        portals,
        chunk_light_list,
        bvh: &bvh_section,
        alpha_lights,
        light_influence,
        sh_volume,
        probe_depth_tiles,
        lightmap,
        direct_sh_volume,
        entity_shadow_lights,
        direct_sh_delta_volumes,
        shadowmask_atlas,
        animated_light_chunks,
        animated_light_weight_maps,
        light_tags,
        delta_sh_volumes,
        animated_direct_sh_delta_volumes,
        billboard_direct_scatter_volume,
        animated_billboard_direct_scatter_delta_volumes,
        data_script,
        map_entities,
        fog_volumes,
        fog_cell_masks,
        emissive,
        area_glow,
        surface_classes,
        sky,
        sdf_atlas,
        navmesh,
        kinematic_geometry,
        trigger_volumes,
        environment_volumes,
        teleporters,
        ghost_links,
        seams,
        blocking_volumes,
        assemblies,
        mover_probe_channel,
        push_forces,
        reflection_probes,
        cell_draw_index: cell_draw_index_section,
        cell_visibility: cell_visibility_section,
        cell_residency_set: cell_residency_set_section,
        section_codec,
        cluster_directory: &cluster_bake.directory,
        sh_mandatory_bound: sh_bound.entries,
        lightmap_pool_bound: lightmap_pool.section,
        seam_windows: seam_windows_section,
        cluster_payload,
        whole_load_sh,
    })?;
    let descriptors: Vec<_> = sections
        .iter()
        .map(|section| section.descriptor.clone())
        .collect();
    let mut footprint = report_section_footprint(
        &descriptors,
        BoundReports {
            sh_mandatory: sh_bound.report,
            lightmap_pool: lightmap_pool.report,
            seam_share,
        },
    );
    footprint.chunk_memo = chunk_memo;
    let largest_payload_bytes = footprint
        .sections
        .iter()
        .map(|section| section.payload_bytes)
        .max()
        .unwrap_or(0);
    write_and_validate_sections_with_cluster_directory_validation(
        output,
        sections,
        Some(ClusterDirectoryValidationInputs {
            cells: &cells_section,
            portals,
            bvh: &bvh_section,
            cell_locator: &locator_section,
            sh: finalized_sh.inventory(),
        }),
    )?;

    for section in &footprint.sections {
        match section.section_name {
            Some(section_name) => log::info!(
                "[Compiler] PRL section footprint: id {} ({section_name:?}), {} payload bytes",
                section.section_id,
                section.payload_bytes,
            ),
            None => log::info!(
                "[Compiler] PRL section footprint: id {}, {} payload bytes",
                section.section_id,
                section.payload_bytes,
            ),
        }
    }
    log::info!(
        "[Compiler] Serialize footprint: {} sections, {} payload bytes, {largest_payload_bytes} byte largest payload; header and section-table bytes excluded; writes materialize one payload at a time",
        footprint.sections.len(),
        footprint.payload_bytes,
    );

    Ok(footprint)
}
