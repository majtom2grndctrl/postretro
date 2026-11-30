// SH base stage over the patch cache: layers cached or shaded, summed, gathered, then freed.
// See: context/lib/build_pipeline.md §Compiler pipeline

use postretro_level_format::sh_volume::OctahedralShVolumeSection;

use super::bake_time::BakeTimeRecord;
use super::bounce::{add_later_bounces_keeping, later_bounce_layers, later_bounce_progress_units};
use super::gather::{PatchGather, PatchLookup};
use super::layer::{LayerKeys, layer_cache_key};
use super::layer_diff::{LayerLocality, PatchDirectLocality};
use super::layer_set::{LayerCache, LayerPlan, ResolvedLayers, resolve_layers};
use super::patches::PatchSet;
use super::sum::PatchRadiance;
use super::volume::{VolumeCache, volume_key};
use super::working_set::ShBaseHandoff;
use crate::bake_control::BakeControl;
use crate::cache::StageCache;
use crate::light_namespaces::StaticBakedLights;
use crate::map_data::MapLight;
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
    bake_sh_volume_over, probe_grid_layout, static_light_refs,
};
use crate::texel_footprint::EmbeddedEmitters;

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
    /// accounting reads it (local-edit-warm-builds Task 12).
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) patch_direct: PatchDirectLocality,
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
    let base = bake_sh_base_with_movers(
        ctx,
        config,
        handoff,
        embedded,
        cache,
        control,
        tile_cap,
        &MoverBounceRequest::default(),
    )
    .0;
    base.depth_tiles.log(tile_cap);
    base
}

/// The bake's outcome as the stage hands it on.
fn outcome(
    lookup: &PoseLookup<'_, '_>,
    movers: &MoverBounceRequest,
    baked: MoverBounceBake,
    sh_base_bake_time: Option<std::time::Duration>,
    patch_direct: PatchDirectLocality,
) -> MoverBounceOutcome {
    MoverBounceOutcome {
        patch_direct,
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
/// of the movers `movers` names whose memo, keyed on this volume's key,
/// misses ([`PoseLookup`]): over the same patches while they live, before
/// the patch cache drops, so a cold build drops it once, after the mover
/// bake. Only a volume hit reads pose memos: every pose key folds the
/// volume's, so on a volume miss every pose bakes and is written. Each
/// mover reduces once all its poses resolve. On a volume miss it
/// reads the bounce one this bake summed, kept before the later bounces add
/// to it, and, when a mover reads them ([`AbsentLaterBounces::needed_by`]),
/// every later bounce this bake gathered, kept apart and memoized under the
/// volume's key ([`AbsentBounceMemo`]). On a hit no patch cache exists, so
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
    cache: Option<&StageCache>,
    control: &BakeControl,
    tile_cap: u32,
    movers: &MoverBounceRequest,
) -> (ShBase, MoverBounceOutcome) {
    let ShBaseHandoff {
        patches,
        light_reach,
        bounce_fill,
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
    control.publish_total(volume_units + movers.jobs.iter().map(job_units).sum::<usize>());

    // An empty grid gathers nothing, so it caches nothing either.
    let caches = cache.filter(|_| !layout.is_empty()).map(|cache| {
        let tracer_epoch = crate::ray_traversal::TRACER_EPOCH;
        let keys = LayerKeys::new(ctx.geometry, ctx.bounce_materials, tracer_epoch);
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
        };
        (LayerCache { cache, keys }, volume)
    });
    if let Some((layers, volume)) = &caches
        && let Some((mut section, depth_tiles, inputs)) = volume.load(&layout, plan.layers.len())
    {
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
                &volume.key,
                movers.uncompressed,
            )),
            ctx.bounce_materials,
            &layout,
            &patches,
            true,
        );
        // The mover-absent later bounces are read only when a pending job
        // re-bakes radiance and needs them, or a slot whose read-back fails
        // does. Where some job reads them but none is pending, their memo is
        // still marked used, so eviction spares it for the next mover edit.
        let absent_memo = AbsentLaterBounces::needed_by(&movers.jobs, bounce_fill)
            .then(|| AbsentBounceMemo::new(volume.cache, &volume.key));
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
        control.advance(volume_units - rerun);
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
        let outcome = outcome(&lookup, movers, baked, recorded, patch_direct);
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
    let lookup = PoseLookup::new(
        movers,
        caches
            .as_ref()
            .map(|(_, volume)| PoseMemo::new(volume.cache, &volume.key, movers.uncompressed)),
        ctx.bounce_materials,
        &layout,
        &patches,
        false,
    );
    let bounce_one = lookup.needs_radiance().then(|| radiance.clone());
    let keeps_absent = lookup.needs_radiance()
        && AbsentLaterBounces::needed_by(lookup.pending.iter().copied(), bounce_fill);
    let id34_resumed = std::time::Instant::now();
    let kept = add_later_bounces_keeping(
        &ctx.ray_ctx(),
        &patches,
        &mut radiance,
        bounce_fill,
        keeps_absent.then_some(0),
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
        bake_sh_volume_over(
            ctx,
            &layout,
            control,
            RadianceSource::Patches(&gather),
            tile_cap,
        )
    };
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
            AbsentBounceMemo::new(volume.cache, &volume.key).put(absent, patch_cache.patches.len());
        }
    }
    #[cfg(test)]
    crate::live_bytes::phase("probe gather");
    // On a volume miss every pose bakes, so the stage built all the posed
    // bakes read, from id 34's own bake: no slot builds more.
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
        volume.store(&mut section, &depth_tiles, &layer_inputs);
    }
    drop(layer_inputs);
    let outcome = outcome(&lookup, movers, baked, Some(id34_time), patch_direct);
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

/// What an id-34 volume hit builds for the movers' posed bakes: the cached
/// layers summed into bounce one, and id 34's later bounces from their memo,
/// else gathered afresh and written back. Built before the mover bake when
/// a pending job needs them, else by the first slot whose read-back fails
/// and needs them, which adds their progress units to the total then.
struct HitRadiance<'a, 'c> {
    ctx: &'a ShBakeCtx<'c>,
    patches: &'a PatchSet,
    lights: &'a [&'a MapLight],
    plan: &'a LayerPlan,
    layers: Option<&'a LayerCache<'a>>,
    absent_memo: Option<&'a AbsentBounceMemo<'a>>,
    bounce_fill: f32,
    control: &'a BakeControl,
    /// The published progress total.
    total: usize,
    /// Whether the published total already counts what is built.
    planned: bool,
    shading_units: usize,
    bounce_units: usize,
}

impl HitRadiance<'_, '_> {
    fn add_units(&mut self, units: usize) {
        if !self.planned {
            self.total += units;
            self.control.publish_total(self.total);
        }
    }
}

impl PosedRadianceSource for HitRadiance<'_, '_> {
    fn bounce_one(&mut self) -> PatchRadiance {
        self.add_units(self.shading_units);
        let resolved = resolve_layers(
            &self.ctx.ray_ctx(),
            self.patches,
            self.lights,
            self.plan,
            self.layers,
            self.control,
        );
        PatchRadiance::sum(self.patches.len(), self.plan, &resolved.layers)
    }

    fn absent(&mut self, bounce_one: &PatchRadiance) -> AbsentLaterBounces {
        self.add_units(self.bounce_units);
        let memo = self
            .absent_memo
            .expect("a job reading id 34's later bounces has their memo");
        if let Some(cached) = memo.get(self.patches.len()) {
            self.control.advance(self.bounce_units);
            return cached;
        }
        let started = std::time::Instant::now();
        let absent = AbsentLaterBounces {
            layers: later_bounce_layers(
                &self.ctx.ray_ctx(),
                self.patches,
                bounce_one,
                self.bounce_fill,
                0,
                self.control,
            ),
        };
        log::info!(
            "[MoverLight] probe channel: id 34's {} later bounce(s) over {} static patch(es) \
             re-traced for the movers, {:.1} s",
            absent.layers.len(),
            self.patches.len(),
            started.elapsed().as_secs_f64()
        );
        memo.put(&absent, self.patches.len());
        absent
    }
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
