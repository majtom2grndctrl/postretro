// Reflection-probe stage run: placement, exclusion, capture and the outcome, with the test entry points that perturb its rule.
// See: context/lib/resource_management.md §5 · build_pipeline.md §Compiler pipeline, §Build Cache

// The parent's imports included: the stage reads the same sections and
// stage pieces the module wires.
use super::*;

/// The bindings placement gives `environment` over a compiled static world,
/// as the stage places them: for tests comparing two face sets of one level.
#[cfg(test)]
pub(crate) fn placed_bindings(
    environment: &EnvironmentVolumesSection,
    authored: &[MapReflectionVolume],
    world: &crate::fixture_pipeline::FixturePipeline,
) -> Vec<postretro_level_format::reflection_probes::ReflectionProbeFluidBinding> {
    let bounds =
        WorldBounds::from_positions(world.geometry.geometry.vertices.iter().map(|v| &v.position))
            .expect("the level has static world");
    let tracer = SceneTracer::new(&world.bvh, &world.primitives, &world.geometry);
    let classifier =
        PointClassifier::new(&world.full_tree, &world.full_exterior_leaves, environment);
    let control = BakeControl::unrestricted();
    let probes = place_probes(
        environment,
        authored,
        &[],
        &PlacementScene {
            tracer: &tracer,
            bounds: &bounds,
            classifier: &classifier,
            governor: control.governor(),
            log: &PlacementLog::default(),
        },
        &ProbeLimit::LevelCap(LEVEL_PROBE_CAP),
    )
    .expect("placement keeps within the cap");
    fluid_bindings(&probes)
}

/// What one run of the stage produced and how its caches served it.
#[derive(Debug, Default)]
pub(crate) struct ReflectionProbeOutcome {
    /// Id 54, or `None` when no probe is kept, so the section is omitted.
    pub(crate) section: Option<ReflectionProbesSection>,
    /// The placement memo: hit on a no-op or a light-only edit. Read by tests
    /// only.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) placement: MemoUse,
    /// The per-probe cache taken as one: a hit when every probe was served
    /// from its entry, a miss when any was captured. Read by tests only.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) capture: MemoUse,
    /// Where a fresh capture's time went; zero when nothing was captured.
    pub(crate) phase_times: CapturePhaseTimes,
    /// Primary rays a fresh capture traced; zero when nothing was captured.
    #[cfg(test)]
    pub(crate) primary_rays: u64,
    /// Probes served from their entries.
    #[cfg(test)]
    pub(crate) probes_hit: usize,
    /// Per probe, in placement order, whether its entry served it.
    #[cfg(test)]
    pub(crate) served: Vec<bool>,
    /// Probes captured whole.
    #[cfg(test)]
    pub(crate) captured_whole: usize,
    /// Per probe, in placement order, what its capture cost.
    #[cfg(test)]
    pub(crate) work: Vec<probe_records::ProbeWork>,
    /// Per probe, in placement order, the primary rays traced again from
    /// its records, by index in capture order.
    #[cfg(test)]
    pub(crate) retraced: Vec<Vec<u32>>,
    /// The build's record pricing; `None` without a cache.
    #[cfg(test)]
    pub(in crate::reflection_probes) admission: Option<RecordAdmission>,
    /// Key and derive operations: identity keys, then each summary face,
    /// lattice probe, delta cell and sdf window derived.
    #[cfg(test)]
    pub(crate) key_work: u64,
}

/// Id 54 for the level, from the cache when its key hits.
pub(crate) fn bake_or_load_reflection_probes(
    inputs: &ReflectionProbeInputs<'_>,
    stage_cache: Option<&StageCache>,
    control: &BakeControl,
) -> anyhow::Result<ReflectionProbeOutcome> {
    bake_or_load_with(
        inputs,
        stage_cache,
        control,
        &ExclusionConstants::PRODUCTION,
        classify_probes_within_boxes,
        Reflectors::SelfTransparent,
    )
}

/// The stage with the rule under `constants`, for tests perturbing them.
#[cfg(test)]
pub(crate) fn bake_or_load_under(
    inputs: &ReflectionProbeInputs<'_>,
    stage_cache: Option<&StageCache>,
    control: &BakeControl,
    constants: &ExclusionConstants,
) -> anyhow::Result<ReflectionProbeOutcome> {
    bake_or_load_with(
        inputs,
        stage_cache,
        control,
        constants,
        classify_probes_within_boxes,
        Reflectors::SelfTransparent,
    )
}

/// The stage with every probe's excluded set forced empty: the unfiltered
/// capture, for tests comparing against it.
#[cfg(test)]
pub(crate) fn bake_or_load_unfiltered(
    inputs: &ReflectionProbeInputs<'_>,
    stage_cache: Option<&StageCache>,
    control: &BakeControl,
) -> anyhow::Result<ReflectionProbeOutcome> {
    bake_or_load_with(
        inputs,
        stage_cache,
        control,
        &ExclusionConstants::PRODUCTION,
        |_, probes, _| vec![Vec::new(); probes.len()],
        Reflectors::SelfTransparent,
    )
}

/// The stage with glossy probes' primary rays under `reflectors`: tests
/// compare the self-transparent capture with the self-occluded ones it
/// exists to avoid.
#[cfg(test)]
pub(crate) fn bake_or_load_with_reflectors(
    inputs: &ReflectionProbeInputs<'_>,
    reflectors: Reflectors,
) -> anyhow::Result<ReflectionProbeOutcome> {
    bake_or_load_with(
        inputs,
        None,
        &BakeControl::unrestricted(),
        &ExclusionConstants::PRODUCTION,
        classify_probes_within_boxes,
        reflectors,
    )
}

/// What a glossy probe's primary rays pass through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reflectors {
    /// Every face in its reflector plane, bound or not: production.
    SelfTransparent,
    /// Nothing: its own floor is in its capture.
    #[cfg(test)]
    Opaque,
    /// Its bound faces alone: a coplanar matte face stays in its capture.
    #[cfg(test)]
    BoundOnly,
}

/// The stage, each placed probe's excluded set from `classify` under
/// `constants`, the instance the key hashes.
fn bake_or_load_with(
    inputs: &ReflectionProbeInputs<'_>,
    stage_cache: Option<&StageCache>,
    control: &BakeControl,
    constants: &ExclusionConstants,
    classify: impl FnOnce(&ExclusionScene<'_>, &[PlacedProbe], &ExclusionConstants) -> Vec<Vec<u32>>,
    reflectors: Reflectors,
) -> anyhow::Result<ReflectionProbeOutcome> {
    // Under the gate alone: without it no sidecar is read and no census logs.
    let world_faces = glossy_placement::glossy_world_faces(inputs, control.governor());
    if inputs.reflection_volumes.is_empty()
        && up_facing_faces(inputs.environment_volumes).is_empty()
        && world_faces.is_empty()
    {
        // Nothing asks for a probe: no unit of work.
        control.publish_total(0);
        return Ok(ReflectionProbeOutcome::default());
    }
    let Some(bounds) = WorldBounds::from_positions(
        inputs
            .geometry
            .geometry
            .vertices
            .iter()
            .map(|v| &v.position),
    ) else {
        log::warn!("[ReflectionProbes] the level has no static world to reflect; no probes");
        control.publish_total(0);
        return Ok(ReflectionProbeOutcome::default());
    };
    let tracer = SceneTracer::new(inputs.bvh, inputs.primitives, inputs.geometry);
    // Placement's memo keys on what placement reads, so a no-op or
    // light-only edit places nothing and replays its drop warnings. Only a
    // build with a cache hashes the geometry placement reads.
    let classifier = PointClassifier::new(
        inputs.tree,
        inputs.exterior_leaves,
        inputs.environment_volumes,
    );
    let stamped;
    let keyed_inputs;
    let inputs = match (stage_cache, inputs.geometry_digests) {
        (Some(_), None) => {
            stamped = GeometryDigests::of(inputs.geometry, GeometryState::Stamped)?;
            keyed_inputs = ReflectionProbeInputs {
                geometry_digests: Some(&stamped),
                ..*inputs
            };
            &keyed_inputs
        }
        _ => inputs,
    };
    // A usable id 51 replaces the level-wide cap with the per-cell fit.
    let fit = CellFitScene::of(inputs)?;
    let limit = match &fit {
        Some(fit) => ProbeLimit::CellFit(fit),
        None => ProbeLimit::LevelCap(inputs.probe_cap),
    };
    let placement_memo = stage_cache
        .map(|cache| {
            let key = placement_key(
                &placement_prefix(inputs)?,
                inputs.reflection_volumes,
                &world_faces,
                inputs.tree,
                inputs.exterior_leaves,
                &limit,
            );
            anyhow::Ok((cache, key))
        })
        .transpose()?;
    let (probes, placement) = place_or_replay(
        placement_memo.as_ref().map(|(cache, key)| (*cache, key)),
        |log| {
            place_probes(
                inputs.environment_volumes,
                inputs.reflection_volumes,
                &world_faces,
                &PlacementScene {
                    tracer: &tracer,
                    bounds: &bounds,
                    classifier: &classifier,
                    governor: control.governor(),
                    log,
                },
                &limit,
            )
        },
    )?;
    // The fit census stops after placement: no capture, so no capture unit.
    #[cfg(test)]
    let census_stop = cell_fit::census_tap::file_placement(&probes);
    #[cfg(not(test))]
    let census_stop = false;
    // One unit for placement, then each probe's capture rows and prefilter,
    // cached or fresh.
    let capture = if census_stop {
        0
    } else {
        capture_units(probes.len(), inputs.tile)
    };
    control.publish_total(1 + capture);
    control.advance(
        if placement == MemoUse::Hit {
            UnitKind::Cached
        } else {
            UnitKind::Fresh
        },
        1,
    );
    if probes.is_empty() || census_stop {
        return Ok(ReflectionProbeOutcome {
            placement,
            ..ReflectionProbeOutcome::default()
        });
    }

    // References are a cheap function of the descriptors; every build logs
    // the lights no probe stores and checks the roster, as a cold one does.
    let references = references(&inputs.sh_volume.animation_descriptors);
    log_negative_references(&references);
    check_roster(inputs, references.len())?;

    // Classification follows placement and the cap, which never see it, and
    // runs on every build: each probe's excluded set keys its capture.
    anyhow::ensure!(
        inputs.capture_override.len() == inputs.brush_volumes.len()
            && inputs.see_through_brushes.len() == inputs.brush_volumes.len()
            && inputs.face_brushes.len() == inputs.geometry.face_index_ranges.len(),
        "{} capture override(s) and {} see-through flag(s) for {} brush(es), \
         {} face brush(es) for {} face(s)",
        inputs.capture_override.len(),
        inputs.see_through_brushes.len(),
        inputs.brush_volumes.len(),
        inputs.face_brushes.len(),
        inputs.geometry.face_index_ranges.len(),
    );
    let excluded = classify(
        &ExclusionScene {
            brush_volumes: inputs.brush_volumes,
            see_through_brushes: inputs.see_through_brushes,
            capture_override: inputs.capture_override,
            face_brush: inputs.face_brushes,
            geometry: inputs.geometry,
            environment_volumes: inputs.environment_volumes,
            world_faces: &world_faces,
        },
        &probes,
        constants,
    );
    anyhow::ensure!(
        excluded.len() == probes.len(),
        "{} excluded set(s) for {} probe(s)",
        excluded.len(),
        probes.len()
    );
    let brush_faces = BrushFaces::new(inputs.face_brushes, inputs.brush_volumes.len());
    let brush_ids = crate::brush_identity::StableBrushId::of_all(inputs.brush_volumes);
    let brushes = CaptureBrushes {
        volumes: inputs.brush_volumes,
        see_through: inputs.see_through_brushes,
        face_brushes: inputs.face_brushes,
        faces: &brush_faces,
        ids: &brush_ids,
    };
    let transparent = match reflectors {
        Reflectors::SelfTransparent => transparent_faces(inputs.geometry, &probes, &world_faces),
        #[cfg(test)]
        Reflectors::Opaque => vec![Vec::new(); probes.len()],
        #[cfg(test)]
        Reflectors::BoundOnly => probes.iter().map(|p| p.world_faces.clone()).collect(),
    };
    let exclusions: Vec<ProbeExclusion<'_>> = probes
        .iter()
        .zip(&excluded)
        .zip(transparent)
        .map(|((probe, set), faces)| {
            ProbeExclusion::new(&tracer, brushes, set, probe).with_transparent_faces(&tracer, faces)
        })
        .collect();
    for (index, exclusion) in exclusions.iter().enumerate() {
        log::info!(
            "[ReflectionProbes] probe {index}: {} brush(es) excluded from its capture",
            exclusion.excluded().len()
        );
    }

    let max_distance = bounds.diagonal() as f32 + 1.0;
    let scene = CaptureScene::of_stage(inputs, tracer, brushes, &references, max_distance)?;
    // Records price each probe's entry at the widest chain any probe carries.
    let mip_count = colour_mip_count(&probes, inputs.tile);
    // Each probe's keys, summary, derived inputs and records are read only
    // by a build with a cache: `--release` and `--no-cache` touch no probe
    // part. Records are priced against the probe budget before any ray.
    let probe_cache = stage_cache.map(|cache| {
        let current = CurrentGeometry::of(inputs.geometry);
        let tile_bytes = reflection_probe_colour_chain_bytes(
            IRRADIANCE_FORMAT_BC6H,
            inputs.tile.dimension(),
            mip_count,
        )
        .unwrap_or(0)
            + reflection_probe_distance_tile_bytes(
                REFLECTION_PROBE_DISTANCE_F16_INVERSE_L1,
                inputs.tile.dimension(),
            )
            .unwrap_or(0);
        let admission = RecordAdmission::of(
            cache.probe_budget(),
            probes.len(),
            inputs.tile.interior(),
            entry_bytes(tile_bytes) as u64,
            current.triangles(),
        );
        admission.warn();
        ProbeCache::new(
            cache,
            IdentityScene::new(
                inputs.geometry,
                brushes,
                constants,
                inputs.glossy_reflections,
                inputs.tile,
                crate::ray_traversal::TRACER_EPOCH,
            ),
            DerivedScene::new(
                &scene,
                inputs.texture_keys,
                inputs.emissive_textures,
                &references,
            ),
            inputs.tile,
            current,
            admission,
        )
    });
    let tally_before = stage_cache.map(PartTally::of);
    let mut captured = capture_probes(
        &scene,
        &probes,
        &exclusions,
        &references,
        probe_cache.as_ref(),
        control,
    )?;
    // The relation and bounds derive from the kept probes each build, cached
    // placement or not; no probe's capture reads them.
    captured.section.reflection_distance = inputs.fit.reflection_distance;
    if let Some(fit) = &fit {
        section_fit(&probes, fit)?.write_into(&mut captured.section);
    }
    let CapturedSection {
        section,
        reports,
        times: phase_times,
        work,
        ..
    } = &captured;
    let counts = WorkCounts::of(work);
    if counts.hit < probes.len() {
        log_phase_times(phase_times);
    }
    if let (Some(cache), Some(before)) = (stage_cache, tally_before) {
        log_cache_line(&counts, probes.len(), &PartTally::of(cache).since(before));
    }
    log_probes(section, reports);
    warn_hidden_reflectors(section, &probes, inputs.environment_volumes, &world_faces);
    Ok(ReflectionProbeOutcome {
        #[cfg(test)]
        primary_rays: captured.primary_rays,
        #[cfg(test)]
        probes_hit: counts.hit,
        #[cfg(test)]
        served: captured
            .work
            .iter()
            .map(|work| {
                matches!(
                    work,
                    probe_records::ProbeWork::Hit | probe_records::ProbeWork::HitJudged
                )
            })
            .collect(),
        #[cfg(test)]
        captured_whole: counts.whole,
        #[cfg(test)]
        work: captured.work.clone(),
        #[cfg(test)]
        retraced: captured.retraced.clone(),
        #[cfg(test)]
        admission: probe_cache.as_ref().map(|cache| cache.admission),
        #[cfg(test)]
        key_work: probe_cache.as_ref().map_or(0, ProbeCache::key_work),
        section: Some(captured.section),
        placement,
        capture: match stage_cache {
            None => MemoUse::Uncached,
            Some(_) if counts.hit == probes.len() => MemoUse::Hit,
            Some(_) => MemoUse::Miss,
        },
        phase_times: captured.times,
    })
}
