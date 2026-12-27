//! Capture's synchronous probe preload: the view's settle set read through
//! the level's retained file and installed in one settled renderer drain,
//! as Settling would make it resident, with no issuer and no async timing.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency), §7.8

use anyhow::{Context, Result, bail};
use postretro_level_format::reflection_probes::{ReflectionProbeClass, ReflectionProbeRecord};
use postretro_level_loader::{DrainBounds, ReflectionProbeStreamSource};
use postretro_render_cpu::reflection_probe_pool::ProbeInstallMode;
use postretro_renderer::{
    LevelSetId, ReflectionProbeClassDrain, ReflectionProbeDrainBatch, ReflectionProbeDrainReport,
    ReflectionProbeInstall, ReflectionProbeStreamFailed,
};

use super::ProbeLevelData;
use crate::probe_streaming::controller::{ProbeDemandFrame, ProbeResidencyController};
use crate::probe_streaming::tables::PerClass;

/// What a preload made drawable, per class.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ProbePreloadSummary {
    /// The streamed pool's slots.
    pub(crate) slots: PerClass<usize>,
    /// The class's compiled pool bound.
    pub(crate) bounds: PerClass<u32>,
    /// The view's settle set: its mandatory probes, every drawn probe among
    /// them, refused ones included.
    pub(crate) settle_set: PerClass<usize>,
    /// Settle-set probes now landed.
    pub(crate) installed: PerClass<usize>,
    /// Drawn probes the pool refused for capacity: they draw unbound, the
    /// miss policy, and the capture report names them.
    pub(crate) refused: PerClass<usize>,
    /// World probes in drawn cells left undemanded because the view has no
    /// camera cell yet (a solid or exterior pose): an upper bound on those
    /// drawing unbound where all-resident draws them, since the
    /// reflection-distance test needs the cell's bounds.
    pub(crate) undemanded_without_cell: usize,
}

/// What one preload of a load's pools leaves for the next.
#[derive(Debug, Default)]
pub(crate) struct PreloadedProbes {
    /// The probes it landed, per class.
    resident: PerClass<Vec<u32>>,
    /// The cell whose probes a view with no camera cell keeps, as play's do: the
    /// last its views stood in, `None` before any.
    held_cell: Option<u32>,
}

// Only a scripted run draws views that owe nothing to those before.
#[cfg(any(test, feature = "observability"))]
impl PreloadedProbes {
    pub(crate) fn held_cell(&self) -> Option<u32> {
        self.held_cell
    }

    /// The next view from no cell keeps `cell`'s probes, or has none to keep.
    /// What is resident stays named: the pools still hold it.
    pub(crate) fn hold_cell(&mut self, cell: Option<u32>) {
        self.held_cell = cell;
    }
}

impl ProbePreloadSummary {
    pub(crate) fn total_refused(&self) -> usize {
        self.refused.water + self.refused.world
    }
}

/// Makes `frame`'s settle set resident in the pools of load `set`: the
/// view's mandatory probes and every probe it draws, under full demand as
/// Settling demands them, read whole from `source` and handed to `install`
/// (the renderer's probe drain, landing synchronously) in one settled batch,
/// so every one draws at full weight from the first frame. A drawn probe past
/// its pool is refused as a miss, logged once by the controller. Fails rather
/// than leave an admitted probe not landed: a capture never renders a partial
/// set.
///
/// `preloaded` is what earlier preloads of `set` left. The probes `frame` does
/// not want leave their slots in this batch, ahead of its installs, so one
/// view's probes never shrink the next one's; the rest stay where they are,
/// unread. A frame that changes nothing calls no `install`. On return
/// `preloaded` holds what this one leaves.
pub(crate) fn preload_probes(
    data: ProbeLevelData,
    records: &[ReflectionProbeRecord],
    set: LevelSetId,
    frame: ProbeDemandFrame<'_>,
    preloaded: &mut PreloadedProbes,
    install: impl FnOnce(
        ReflectionProbeDrainBatch,
    ) -> Result<ReflectionProbeDrainReport, ReflectionProbeStreamFailed>,
) -> Result<ProbePreloadSummary> {
    let ProbeLevelData { source, tables } = data;
    let mut controller = ProbeResidencyController::new(tables);
    controller.set_full_demand(true);
    controller.hold_cell(preloaded.held_cell, frame.cells.lead);
    controller
        .update(frame, 0.0)
        .map_err(anyhow::Error::new)
        .context("[Probe streaming] capture preload demand")?;
    preloaded.held_cell = controller.held_cell();
    let resident = &mut preloaded.resident;
    let mut summary = ProbePreloadSummary {
        undemanded_without_cell: controller.undemanded_without_cell(),
        ..ProbePreloadSummary::default()
    };
    let mut classes = Vec::new();
    for class in ReflectionProbeClass::ALL {
        summary.slots[class] = controller.tables().slots(class);
        summary.bounds[class] = controller.tables().bound(class);
        summary.settle_set[class] = controller.settle_set(class).len();
        summary.refused[class] = controller.refused(class).len();
        let wanted: Vec<u32> = controller
            .wanted(class)
            .filter(|&probe| {
                controller
                    .tier(class, probe)
                    .is_some_and(|tier| tier.is_mandatory())
            })
            .collect();
        let held = std::mem::take(&mut resident[class]);
        let (kept, evict): (Vec<u32>, Vec<u32>) =
            held.into_iter().partition(|probe| wanted.contains(probe));
        let mut installs = Vec::with_capacity(wanted.len() - kept.len());
        for &probe in wanted.iter().filter(|probe| !kept.contains(probe)) {
            installs.push(read_install(&source, records, class, probe)?);
        }
        let plan = controller.plan_drain(class, &wanted);
        if plan.install.len() != wanted.len() || !plan.evict.is_empty() {
            bail!(
                "[Probe streaming] capture preload planned {} of {} {class} probe(s) and {} \
                 eviction(s) over an empty pool",
                plan.install.len(),
                wanted.len(),
                plan.evict.len()
            );
        }
        for &probe in &kept {
            controller.mark_landed(class, probe);
        }
        resident[class] = kept;
        if !installs.is_empty() || !evict.is_empty() {
            classes.push(ReflectionProbeClassDrain {
                class,
                evict,
                installs,
            });
        }
    }
    if !classes.is_empty() {
        let ReflectionProbeDrainReport { outcome, landed } = install(ReflectionProbeDrainBatch {
            set,
            mode: ProbeInstallMode::Settled,
            bounds: DrainBounds::Lifted,
            classes,
        })
        .map_err(|error| anyhow::anyhow!("[Probe streaming] capture preload: {error}"))?;
        let outcome = outcome
            .map_err(|error| anyhow::anyhow!("[Probe streaming] capture preload drain: {error}"))?;
        if !outcome.refused.is_empty() {
            bail!(
                "[Probe streaming] capture preload: the renderer's pools refused {} planned \
                 install(s)",
                outcome.refused.len()
            );
        }
        for probe in landed.iter().filter(|probe| probe.shown) {
            controller.mark_landed(probe.class, probe.probe);
            resident[probe.class].push(probe.probe);
        }
    }
    for class in ReflectionProbeClass::ALL {
        summary.installed[class] = controller.landed_count(class);
    }
    if controller.unsettled() != Some(0) {
        bail!("[Probe streaming] capture preload left settle-set probes not landed");
    }
    Ok(summary)
}

/// `probe`'s whole `class` record as stored: its table record, colour chain
/// and distance tile, the distance tile checked as the decoder checks it.
fn read_install(
    source: &ReflectionProbeStreamSource,
    records: &[ReflectionProbeRecord],
    class: ReflectionProbeClass,
    probe: u32,
) -> Result<ReflectionProbeInstall> {
    let record = *records
        .get(probe as usize)
        .with_context(|| format!("[Probe streaming] probe {probe} is past the records"))?;
    let (colour, distance) = record
        .tile(class)
        .and_then(|tile| source.tile_ranges(class, tile))
        .with_context(|| format!("[Probe streaming] probe {probe} has no {class} tile"))?;
    let colour = source.read_file_span(colour)?;
    let distance = source.read_file_span(distance)?;
    if !ReflectionProbeStreamSource::distance_tile_valid(&distance) {
        bail!(
            "[Probe streaming] probe {probe}'s {class} distance tile holds a negative or \
             non-finite value"
        );
    }
    Ok(ReflectionProbeInstall {
        probe,
        record,
        colour,
        distance,
    })
}
