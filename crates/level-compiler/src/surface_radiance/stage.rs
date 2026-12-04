// SH base stage over the patch cache: layers cached or shaded, summed, gathered, then freed.
// See: context/lib/build_pipeline.md §Compiler pipeline

use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::bake_time::BakeTimeRecord;
use super::bounce::{add_later_bounces_keeping, later_bounce_progress_units};
use super::gather::{PatchGather, PatchLookup};
use super::layer::{LayerKeys, layer_cache_key};
use super::layer_diff::{LayerLocality, PatchDirectLocality};
use super::layer_set::{LayerCache, LayerPlan, ResolvedLayers, resolve_layers};
use super::patches::PatchSet;
use super::ray_record::{
    RayRecordLocality, StageRecords, gather_recorded_probes, mark_listed_manifest,
};
use super::sum::PatchRadiance;
use super::volume::{VolumeCache, volume_key};
use super::working_set::ShBaseHandoff;
use super::world_key::{WorldKeyInputs, mover_world_key};
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::digest::GeometryDigests;
#[cfg(test)]
use crate::digest::GeometryState;
use crate::light_namespaces::StaticBakedLights;
#[cfg(test)]
use crate::mover_probe_channel::MoverBounceStates;
#[cfg(test)]
use crate::mover_probe_channel::PosedBounce;
use crate::mover_probe_channel::{
    AbsentBounceMemo, AbsentLaterBounces, BounceBlocks, MoverBounceBake, MoverBounceJob,
    MoverBounceRefusal, MoverBounceRequest, MoverPoseBounces, PoseLookup, PoseMemo,
    PosedRadianceSource, SkipCounts, SlotRadiance, StaticBounce, bake_mover_bounce,
    poses_progress_units,
};
use crate::sh_bake::{
    GatheredVolume, ProbeDepthTiles, RadianceSource, ShBakeCtx, ShConfig, animation_tables,
    bake_sh_volume_over, gather_volume_with, probe_grid_layout, static_light_refs,
};
use crate::texel_footprint::EmbeddedEmitters;

mod hit_radiance;

use hit_radiance::HitRadiance;

/// The bake-only cache one SH base bake builds: the gate's patches and
/// the radiance the probe gather reads over them, every static light's
/// summed bounce one plus the map's fill of later bounces. It lives
/// only inside [`bake_sh_base`], dropped once the gather ends and before
/// the volume's cache write, so it is freed before the delta SH stage
/// begins; only the id-34 section leaves.
struct PatchCache {
    patches: PatchSet,
    radiance: PatchRadiance,
}

#[cfg(test)]
impl Drop for PatchCache {
    fn drop(&mut self) {
        stage_events::record(stage_events::PATCH_CACHE_DROPPED);
    }
}

/// What the SH base stage hands on: id 34 and, from the same gather, the
/// probe depth tiles (id 59).
#[derive(Debug, PartialEq)]
pub(crate) struct ShBase {
    pub(crate) section: OctahedralShVolumeSection,
    pub(crate) depth_tiles: ProbeDepthTiles,
}

/// What the mover probe channel's bounce bake hands on beside id 34.
#[derive(Default)]
pub(crate) struct MoverBounceOutcome {
    /// Id 57's bounce and depth blocks, every mover finished into them.
    pub(crate) blocks: BounceBlocks,
    /// Each finished mover with mid poses and what its skips kept.
    pub(crate) skips: Vec<(u32, SkipCounts)>,
    /// The movers' depth passed the tile range, or their blocks the payload
    /// cap: the build fails by this name. The bake stopped at the mover
    /// that passed it.
    pub(crate) refused: Option<MoverBounceRefusal>,
    /// One per production job, in request order: the posed bounces each
    /// pose holds, served or baked.
    pub(crate) pose_bounces: Vec<MoverPoseBounces>,
    /// Id 34's bake time: this build's own when it baked id 34, else the
    /// time recorded under its volume key, else `None`.
    pub(crate) sh_base_bake_time: Option<std::time::Duration>,
    /// Id 34's patch-direct layers: per layer, hit, diffed or shaded whole,
    /// with the patches and samples it traced and copied. A volume hit
    /// reports every layer hit. The stage logs it; the build's progress
    /// and the Build Summary's cost causes read it.
    pub(crate) patch_direct: PatchDirectLocality,
    /// Id 34's later-bounce and gather rays against their records: re-traced
    /// by reason, re-evaluated, chunks written and carried. A volume hit
    /// traces none. The stage logs it; the Build Summary's cost causes read
    /// it.
    pub(crate) ray_records: RayRecordLocality,
    /// Each pose's re-bake, when the request keeps them: the full re-bake.
    #[cfg(test)]
    pub(crate) poses: Vec<PosedBounce>,
    /// Each finished mover's reduced states before its skips, when the
    /// request keeps them.
    #[cfg(test)]
    pub(crate) reduced: Vec<MoverBounceStates>,
}

/// [`bake_sh_base_with_movers`] with no mover poses: id 34 and id 59 alone,
/// with the depth tiles' once-per-build line.
#[cfg(test)]
pub(crate) fn bake_sh_base(
    ctx: &ShBakeCtx<'_>,
    config: &ShConfig,
    handoff: ShBaseHandoff,
    embedded: &EmbeddedEmitters,
    cache: Option<&StageCache>,
    control: &BakeControl,
    tile_cap: u32,
) -> ShBase {
    let digests = cache.map(|_| {
        GeometryDigests::of(ctx.geometry, GeometryState::PreAtlas).expect("the geometry digests")
    });
    let base = bake_sh_base_with_movers(
        ctx,
        config,
        handoff,
        embedded,
        ShBaseCache::of(cache, digests.as_ref()),
        control,
        tile_cap,
        &MoverBounceRequest::default(),
    )
    .0;
    base.depth_tiles.log(tile_cap);
    base
}

/// The build cache as the SH base bake keys it: the cache, and the digests
/// of the pre-atlas geometry the bake reads, taken once per build.
#[derive(Clone, Copy)]
pub(crate) struct ShBaseCache<'a> {
    pub(crate) cache: &'a StageCache,
    pub(crate) geometry: &'a GeometryDigests,
}

impl<'a> ShBaseCache<'a> {
    /// `cache` keyed by `geometry`; a build holds the digests exactly when it
    /// holds a cache.
    pub(crate) fn of(
        cache: Option<&'a StageCache>,
        geometry: Option<&'a GeometryDigests>,
    ) -> Option<Self> {
        debug_assert_eq!(cache.is_some(), geometry.is_some());
        cache
            .zip(geometry)
            .map(|(cache, geometry)| Self { cache, geometry })
    }
}

/// The bake's outcome as the stage hands it on.
fn outcome(
    lookup: &PoseLookup<'_, '_>,
    movers: &MoverBounceRequest,
    baked: MoverBounceBake,
    sh_base_bake_time: Option<std::time::Duration>,
    patch_direct: PatchDirectLocality,
    ray_records: RayRecordLocality,
) -> MoverBounceOutcome {
    MoverBounceOutcome {
        patch_direct,
        ray_records,
        blocks: baked.blocks,
        skips: baked.skips,
        refused: baked.refused,
        pose_bounces: lookup.pose_bounces(movers),
        sh_base_bake_time,
        #[cfg(test)]
        poses: baked.poses,
        #[cfg(test)]
        reduced: baked.reduced,
    }
}

/// Hold id 34's later bounces in the test ledger while they live.
#[cfg(test)]
fn hold_absent(absent: Option<&AbsentLaterBounces>) -> Option<crate::live_bytes::Held> {
    absent.map(|absent| crate::live_bytes::hold("mover absent later bounces", absent.heap_bytes()))
}

/// Bake id 34 through the surface radiance cache. Each distinct static
/// light content shades one layer over the patches in its reach, seeded by
/// its content digest ([`LayerPlan`]). The layers sum in content order into
/// bounce one; the later bounces gather patch to patch at the gate's fill
/// ([`ShBaseHandoff::bounce_fill`]), and the probe gather reads the result
/// by bilinear lookup. No layer keys on the fill. `embedded` is the bounce
/// family's set ([`crate::direct_sh_bake::bounce_embedded_emitters`]),
/// keyed by static-light position.
///
/// With `cache`, the plan (digests and flags alone, no shading) and the
/// probe grid key the gathered volume ([`volume_key`]). A hit is id 34 with
/// its animation tables rebuilt from this build's lights: no layer is read,
/// and every layer it sums is marked used so eviction spares them. A miss
/// reads each layer from the cache or shades it and writes it back the
/// moment it finishes, then sums, bounces, gathers and writes the volume.
/// Cache reads and writes take no governor permit. Cold (`cache == None`)
/// and warm bake the same bytes. Progress counts one unit per patch chunk
/// of each layer's reach, then one per patch chunk of each later bounce,
/// then one per probe, then each mover job's own units
/// ([`MoverBounceJob::progress_units`]). A volume hit advances id 34's units
/// at once, less the layers and later bounces the movers re-run, and
/// re-publishes the total with each pose at the count its memo lookup
/// resolves; a memo-hit pose advances as its slot reads it back. A slot
/// whose read-back fails and builds the layers or later bounces adds their
/// units to the total as it builds them.
///
/// The gather's hits also bin into each valid probe's depth tile, kept when
/// it changes the probe's visibility, at most `tile_cap` per level
/// (production passes `MAX_PROBE_DEPTH_TILES`). The tiles ride the volume
/// entry; the caller logs their kept and dropped counts once, after mover
/// depth reserves its share of the range.
///
/// Then the mover probe channel's bounce and depth bake runs for every pose
/// of the movers `movers` names whose memo misses ([`PoseLookup`]): over the
/// same patches while they live, before the patch cache drops, so a cold
/// build drops it once, after the mover bake. A pose memo keys on the
/// whole world by stable content ([`mover_world_key`]), not on this
/// volume's key, so a volume miss reads them too: a renumbering (a brush or
/// side reorder) misses the volume and holds every pose, and any edit to
/// geometry, a material or a light misses every pose. Each mover reduces
/// once all its poses resolve. On a volume miss it reads the bounce one
/// this bake summed, kept before the later bounces add to it, and, when a
/// mover reads them ([`AbsentLaterBounces::needed_by`]), every later bounce
/// this bake gathered, kept apart and memoized under the whole-world key
/// ([`AbsentBounceMemo`]). On a hit no patch cache exists, so
/// it sums the cached layers over the gate's patch set and reads those
/// later bounces from their memo, gathering them afresh only on its miss. A
/// mover at `light_bounces` 0 needs neither. An empty request keeps nothing
/// extra and bakes today's bytes.
///
/// A build that bakes id 34 times it, layers to gather without the movers,
/// and records that time under the volume's key ([`BakeTimeRecord`]); a
/// volume hit reads the recorded time. Either is handed on for the Build
/// Summary's `--release` projection.
// `bake_sh_base`'s inputs plus the request.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bake_sh_base_with_movers(
    ctx: &ShBakeCtx<'_>,
    config: &ShConfig,
    handoff: ShBaseHandoff,
    embedded: &EmbeddedEmitters,
    cache: Option<ShBaseCache<'_>>,
    control: &BakeControl,
    tile_cap: u32,
    movers: &MoverBounceRequest,
) -> (ShBase, MoverBounceOutcome) {
    let ShBaseHandoff {
        patches,
        light_reach,
        bounce_fill,
        ray_records: ray_record_verdict,
    } = handoff;
    let lights = static_light_refs(ctx);
    let plan = LayerPlan::new(&lights, &light_reach, embedded);
    let layout = probe_grid_layout(ctx, config);
    #[cfg(test)]
    let _held = [
        crate::live_bytes::hold_vec("per-light metadata", &lights),
        crate::live_bytes::hold_vec("per-light metadata", &light_reach),
        crate::live_bytes::hold_vec("probe layout", &layout.probe_positions),
        crate::live_bytes::hold_vec("probe layout", &layout.validity),
    ];
    #[cfg(test)]
    crate::live_bytes::phase("plan and probe layout");
    let shading_units = plan.progress_units();
    let bounce_units = later_bounce_progress_units(patches.len(), bounce_fill);
    let volume_units = shading_units + bounce_units + layout.total_probes();
    let valid_probes = layout.validity.iter().filter(|&&valid| valid != 0).count();
    let job_units = |job: &MoverBounceJob| job.progress_units(valid_probes, &patches, bounce_fill);
    let slot_units = |job: &MoverBounceJob, poses: &[_]| {
        poses_progress_units(job, poses, valid_probes, &patches, bounce_fill, |_| true)
    };
    let mut miss_total = volume_units + movers.jobs.iter().map(job_units).sum::<usize>();
    control.publish_total(miss_total);

    // An empty grid gathers nothing, so it caches nothing either.
    let caches = cache
        .filter(|_| !layout.is_empty())
        .map(|ShBaseCache { cache, geometry }| {
            let tracer_epoch = crate::ray_traversal::TRACER_EPOCH;
            let keys = LayerKeys::new(ctx.geometry, geometry, ctx.bounce_materials, tracer_epoch);
            let volume = VolumeCache {
                cache,
                key: volume_key(
                    &keys,
                    &plan,
                    &layout,
                    config.probe_spacing,
                    bounce_fill,
                    tracer_epoch,
                    tile_cap,
                ),
                world: mover_world_key(&WorldKeyInputs {
                    geometry: ctx.geometry,
                    materials: ctx.bounce_materials,
                    layer_keys: &keys,
                    plan: &plan,
                    layout: &layout,
                    probe_spacing: config.probe_spacing,
                    bounce_fill,
                    tile_cap,
                }),
            };
            (LayerCache { cache, keys }, volume)
        });
    if let Some((layers, volume)) = &caches
        && let Some((mut section, depth_tiles, inputs, manifest)) =
            volume.load(&layout, plan.layers.len())
    {
        let ray_records = mark_listed_manifest(volume.cache, manifest);
        for (planned, input) in plan.layers.iter().zip(&inputs) {
            layers.cache.mark_used_identified(
                &layer_cache_key(input),
                &layers.keys.identity(planned.digest),
            );
        }
        drop(inputs);
        let patch_direct = PatchDirectLocality {
            layers: plan
                .layers
                .iter()
                .map(|planned| LayerLocality::hit(planned.light, planned.reach))
                .collect(),
        };
        (section.animation_descriptors, section.slot_for_map_light) = animation_tables(ctx);
        #[cfg(test)]
        let _section = [
            crate::live_bytes::hold(
                "id-34 section",
                crate::sh_bake::section_heap_bytes(&section),
            ),
            crate::live_bytes::hold("probe depth tiles", depth_tiles.heap_bytes()),
        ];
        #[cfg(test)]
        crate::live_bytes::phase("volume load");
        let lookup = PoseLookup::new(
            movers,
            Some(PoseMemo::new(
                volume.cache,
                &volume.world,
                movers.uncompressed,
                &layout,
                &ctx.geometry.texture_names.names,
            )),
            ctx.bounce_materials,
            ctx.geometry,
            &patches,
        );
        // The mover-absent later bounces are read only when a pending job
        // re-bakes radiance and needs them, or a slot whose read-back fails
        // does. Where some job reads them but none is pending, their memo is
        // still marked used, so eviction spares it for the next mover edit.
        let absent_memo = AbsentLaterBounces::needed_by(&movers.jobs, bounce_fill)
            .then(|| AbsentBounceMemo::new(volume.cache, &volume.world));
        let reads_absent = lookup.needs_radiance()
            && AbsentLaterBounces::needed_by(lookup.pending.iter().copied(), bounce_fill);
        if let Some(memo) = absent_memo.as_ref().filter(|_| !reads_absent) {
            memo.mark_used();
        }
        // The movers re-run the layers for bounce one, and id 34's later
        // bounces when they read them, and those advance as they run; a
        // memo hit on the later bounces advances theirs at once. A slot
        // whose read-back fails and builds them adds their units then.
        let rerun = if lookup.needs_radiance() {
            shading_units + if reads_absent { bounce_units } else { 0 }
        } else {
            0
        };
        // A pose a `high` entry serves holds more bounces than the build
        // bakes: the total counts each pose at the count it resolves at.
        let total = volume_units + lookup.total_units(movers, slot_units);
        control.publish_total(total);
        // Served whole by the volume entry; what the movers re-run
        // advances as it runs.
        control.advance_cached(volume_units - rerun);
        let mut source = HitRadiance {
            ctx,
            patches: &patches,
            lights: &lights,
            plan: &plan,
            layers: caches.as_ref().map(|(layers, _)| layers),
            absent_memo: absent_memo.as_ref(),
            bounce_fill,
            control,
            total,
            planned: true,
            shading_units,
            bounce_units,
        };
        let bounce_one = lookup.needs_radiance().then(|| source.bounce_one());
        let absent = bounce_one
            .as_ref()
            .filter(|_| reads_absent)
            .map(|bounce_one| source.absent(bounce_one));
        #[cfg(test)]
        let _absent = hold_absent(absent.as_ref());
        // Anything built past here is a slot's failed read-back: unplanned.
        source.planned = false;
        let baked = bake_mover_bounce(
            ctx,
            &StaticBounce {
                patches: &patches,
                lights: &lights,
                plan: &plan,
                bounce_fill,
                layout: &layout,
                base: &section,
                depth_tiles: &depth_tiles,
            },
            &mut SlotRadiance::new(bounce_one.as_ref(), absent.as_ref(), Some(&mut source)),
            lookup.slots(movers),
            movers,
            lookup.memo(),
            control,
        );
        #[cfg(test)]
        if !movers.is_empty() {
            stage_events::record(stage_events::MOVER_BOUNCE_DONE);
            crate::live_bytes::phase("mover bake");
        }
        let recorded = BakeTimeRecord::new(volume.cache, &volume.key).get();
        let outcome = outcome(&lookup, movers, baked, recorded, patch_direct, ray_records);
        return (
            ShBase {
                section,
                depth_tiles,
            },
            outcome,
        );
    }

    // Id 34's own bake, from its layers to its gather, without the movers':
    // the time a mover's `--release` bounce bake is projected from.
    let id34_started = std::time::Instant::now();
    let ResolvedLayers {
        layers,
        inputs: layer_inputs,
        locality: patch_direct,
    } = resolve_layers(
        &ctx.ray_ctx(),
        &patches,
        &lights,
        &plan,
        caches.as_ref().map(|(layers, _)| layers),
        control,
    );
    if caches.is_some() {
        patch_direct.log(|static_light| ctx.static_lights.entries()[static_light].source_index);
    }
    #[cfg(test)]
    crate::live_bytes::phase("layers");
    let mut radiance = PatchRadiance::sum(patches.len(), &plan, &layers);
    #[cfg(test)]
    crate::live_bytes::phase("sum");
    drop(layers);
    // The pose lookup and the movers' copy of bounce one are mover work:
    // id 34's recorded time leaves them out.
    let id34_before_movers = id34_started.elapsed();
    // A volume miss still reads the pose memos: they key on the whole world
    // by stable content, so a renumbering that misses the volume (a brush
    // or side reorder) holds every pose. A held pose reads back at its slot
    // against the id 34 this bake gathers.
    let lookup = PoseLookup::new(
        movers,
        caches.as_ref().map(|(_, volume)| {
            PoseMemo::new(
                volume.cache,
                &volume.world,
                movers.uncompressed,
                &layout,
                &ctx.geometry.texture_names.names,
            )
        }),
        ctx.bounce_materials,
        ctx.geometry,
        &patches,
    );
    let lookup_total = volume_units + lookup.total_units(movers, slot_units);
    if lookup_total != miss_total {
        miss_total = lookup_total;
        control.publish_total(miss_total);
    }
    // Bounce one and the later bounces are kept as for every job, held or
    // not, so a slot whose read-back fails bakes from them: no slot builds
    // more.
    let needs_radiance = movers.jobs.iter().any(|job| job.bounces > 0);
    let bounce_one = needs_radiance.then(|| radiance.clone());
    let keeps_absent =
        needs_radiance && AbsentLaterBounces::needed_by(movers.jobs.iter(), bounce_fill);
    let id34_resumed = std::time::Instant::now();
    // The later bounces and the gather read and keep ray records when the
    // gate priced them under the ceiling; the later bounces trace only when
    // bounce one carries light and the fill keeps them.
    let records = StageRecords::open(
        caches.as_ref().map(|(_, volume)| volume.cache),
        ray_record_verdict,
        &ctx.ray_ctx(),
        &patches,
        &layout,
        config.probe_spacing,
        bounce_fill != 0.0 && !radiance.is_zero(),
    );
    let kept = add_later_bounces_keeping(
        &ctx.ray_ctx(),
        &patches,
        &mut radiance,
        bounce_fill,
        keeps_absent.then_some(0),
        records.session(),
        control,
    );
    let absent = keeps_absent.then_some(AbsentLaterBounces { layers: kept });
    if let Some(absent) = &absent {
        log::info!(
            "[MoverLight] probe channel: id 34's {} later bounce(s) over {} static patch(es) kept \
             for the movers from its own bake",
            absent.layers.len(),
            patches.len()
        );
    }
    #[cfg(test)]
    let _absent = hold_absent(absent.as_ref());
    #[cfg(test)]
    crate::live_bytes::phase("later bounces");
    let patch_cache = PatchCache { patches, radiance };
    let GatheredVolume {
        mut section,
        depth_tiles,
    } = {
        let gather = PatchGather::new(
            &patch_cache.patches,
            &patch_cache.radiance,
            PatchLookup::PRODUCTION,
        );
        match records.session() {
            Some(session) => gather_volume_with(ctx, &layout, tile_cap, |probes| {
                gather_recorded_probes(session, &ctx.ray_ctx(), &layout, probes, &gather, control)
            }),
            None => bake_sh_volume_over(
                ctx,
                &layout,
                control,
                RadianceSource::Patches(&gather),
                tile_cap,
            ),
        }
    };
    let (ray_records, manifest) = records.finish(&ctx.ray_ctx(), &layout, config.probe_spacing);
    #[cfg(test)]
    let _section = [
        crate::live_bytes::hold(
            "id-34 section",
            crate::sh_bake::section_heap_bytes(&section),
        ),
        crate::live_bytes::hold("probe depth tiles", depth_tiles.heap_bytes()),
    ];
    let id34_time = id34_before_movers + id34_resumed.elapsed();
    if let Some((_, volume)) = &caches {
        BakeTimeRecord::new(volume.cache, &volume.key).put(id34_time);
        if let Some(absent) = &absent {
            AbsentBounceMemo::new(volume.cache, &volume.world).put(
                absent,
                &patch_cache.patches,
                ctx.geometry,
            );
        }
    }
    #[cfg(test)]
    crate::live_bytes::phase("probe gather");
    // The stage built all the posed bakes read, from id 34's own bake: no
    // slot builds more.
    let baked = bake_mover_bounce(
        ctx,
        &StaticBounce {
            patches: &patch_cache.patches,
            lights: &lights,
            plan: &plan,
            bounce_fill,
            layout: &layout,
            base: &section,
            depth_tiles: &depth_tiles,
        },
        &mut SlotRadiance::new(bounce_one.as_ref(), absent.as_ref(), None),
        lookup.slots(movers),
        movers,
        lookup.memo(),
        control,
    );
    #[cfg(test)]
    if !movers.is_empty() {
        stage_events::record(stage_events::MOVER_BOUNCE_DONE);
        crate::live_bytes::phase("mover bake");
    }
    #[cfg(test)]
    drop(_absent);
    drop(absent);
    drop(bounce_one);
    drop(patch_cache);
    if let Some((_, volume)) = &caches {
        volume.store(&mut section, &depth_tiles, &layer_inputs, manifest);
    }
    drop(layer_inputs);
    let outcome = outcome(
        &lookup,
        movers,
        baked,
        Some(id34_time),
        patch_direct,
        ray_records,
    );
    #[cfg(test)]
    crate::live_bytes::phase("volume store");
    (
        ShBase {
            section,
            depth_tiles,
        },
        outcome,
    )
}

/// Warn once for each static light only the bounce family's test flags:
/// an `sdf`-shadowed light, whose direct shadow bakes no texel or probe, so
/// the lightmap stage never names it. Lights the probe-point set flags, a
/// subset of the bounce set
/// ([`crate::direct_sh_bake::probe_point_emitters`]), keep that stage's
/// line. Both sets are keyed by position in `static_lights`.
/// Called on the caller thread every compile, cold or warm.
pub(crate) fn warn_bounce_only_emitters(
    bounce: &EmbeddedEmitters,
    probes: &EmbeddedEmitters,
    static_lights: &StaticBakedLights<'_>,
    light_source_labels: &[String],
) {
    let entries = static_lights.entries();
    EmbeddedEmitters::warn_bounce_only(
        "static",
        bounce,
        probes,
        |position| entries.get(position).map(|entry| entry.light),
        |position| {
            entries
                .get(position)
                .and_then(|entry| light_source_labels.get(entry.source_index))
                .map(String::as_str)
        },
    );
}

/// Ordered markers the pipeline's stage boundaries leave on the compiling
/// thread, so a test can see the patch cache freed before the next stage.
#[cfg(test)]
pub(crate) mod stage_events {
    use std::cell::RefCell;

    pub(crate) const PATCH_CACHE_DROPPED: &str = "surface radiance patch cache dropped";
    pub(crate) const MOVER_BOUNCE_DONE: &str = "mover probe channel bounce done";

    thread_local! {
        static EVENTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn record(event: impl Into<String>) {
        EVENTS.with(|events| events.borrow_mut().push(event.into()));
    }

    pub(crate) fn take() -> Vec<String> {
        EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
    }
}
