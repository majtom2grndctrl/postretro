//! Session-local reflection-probe residency policy, one state per class:
//! demand, hysteresis, refusal and the settle answer. Reads cell-graph facts
//! only; it never sees a camera point.
//! See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency)

use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_visibility::VisibleCells;

#[cfg(any(test, feature = "capture"))]
use super::demand::ProbeTier;
use super::demand::{ClassDemand, DemandInputs, DemandScratch, DrawnDemand};
use super::tables::{PerClass, ProbeLevelTables};
use super::{PROBE_HYSTERESIS_SECONDS, ProbeStreamingError};
use crate::streaming::cell_demand::{DemandFrame, PathDemand};
use crate::streaming::drain_budget::DrainClass;

/// One frame's demand input.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProbeDemandFrame<'a> {
    /// The level's cell-demand frame: id 51, the camera cell, the visibility
    /// path and lead L. Its `visible_cells` holds the planar mirror's cells
    /// too and is never read here: cells only the mirror reaches add no
    /// probe demand.
    pub(crate) cells: DemandFrame<'a>,
    /// The cells the main view draws.
    pub(crate) main_view_cells: &'a VisibleCells,
}

/// An admitted target's rank inputs on the shared drain scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProbeTarget {
    pub(crate) drain_class: DrainClass,
    pub(crate) priority: u32,
    pub(crate) lead: u32,
}

/// Per class; cumulative since the controller was built except the gauges.
/// Test-only: no build reads them, and capture's preload runs under full
/// demand with no later drain, so its misses and yields are always 0.
#[cfg(test)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ProbeResidencyCounters {
    pub(crate) installs: u64,
    pub(crate) evictions: u64,
    /// Ready reads a drain discarded: no longer targeted, or already resident.
    pub(crate) dropped: u64,
    /// Ready band reads a drain found no free slot for.
    pub(crate) yielded: u64,
    /// Ready probes a drain's time budget left unreached, each time it did.
    /// Controller-level tests check cuts here; the session's plan counters
    /// carry the same count for the playback row.
    pub(crate) cut: u64,
    /// Drawn-not-resident episodes, counted once per continuous episode in
    /// play.
    pub(crate) misses: u64,
    /// Gauge: drawn probes the latest play update found not landed.
    pub(crate) last_frame_drawn_not_resident: u32,
    /// Gauge: mandatory probes the pool's slots do not reach.
    pub(crate) refused: u32,
}

#[derive(Debug)]
pub(super) struct ClassResidency {
    /// Planned: the plan gives the probe a slot, whether or not its batch has
    /// landed. Planning, reads and eviction go by this alone.
    pub(super) planned: Vec<bool>,
    /// Planned probes, ascending: what departures and victims scan, so a
    /// drain's work follows the pool's slots, not the level's probe count.
    pub(super) planned_ids: Vec<u32>,
    /// Landed: the renderer has written the probe's map entry, so frames draw
    /// it. Only a planned probe is landed. What waits on drawable probes (the
    /// settle answer, capture's preload) reads this.
    pub(super) landed: Vec<bool>,
    /// When a planned probe left demand; `None` while demanded.
    pub(super) left_demand_at: Vec<Option<f64>>,
    pub(super) last_drawn_at: Vec<f64>,
    /// Band probes a drain had no room for: untargeted while they stay band,
    /// until the camera cell or L changes, so they cannot thrash. A recompute
    /// that makes one mandatory clears it.
    pub(super) suppressed: Vec<bool>,
    #[cfg(test)]
    miss_epoch: Vec<u32>,
    /// A camera cell's refusal has been logged.
    refusal_warned: bool,
    /// What no camera cell yet (solid or exterior) costs has been logged:
    /// apart from `refusal_warned`, so a later cell's overflow still logs.
    no_cell_warned: bool,
    #[cfg(test)]
    pub(super) counters: ProbeResidencyCounters,
    /// The latest drain's evictions, so a batch the renderer refuses restores
    /// them exactly.
    pub(super) last_evicted: Vec<EvictedProbe>,
}

/// An evicted probe as it was: when it had left demand, and whether it had
/// landed.
#[derive(Debug, Clone, Copy)]
pub(super) struct EvictedProbe {
    pub(super) probe: u32,
    pub(super) left_demand_at: Option<f64>,
    pub(super) landed: bool,
}

impl ClassResidency {
    fn new(probe_count: usize) -> Self {
        Self {
            planned: vec![false; probe_count],
            planned_ids: Vec::new(),
            landed: vec![false; probe_count],
            left_demand_at: vec![None; probe_count],
            last_drawn_at: vec![f64::NEG_INFINITY; probe_count],
            suppressed: vec![false; probe_count],
            #[cfg(test)]
            miss_epoch: vec![0; probe_count],
            refusal_warned: false,
            no_cell_warned: false,
            #[cfg(test)]
            counters: ProbeResidencyCounters::default(),
            last_evicted: Vec::new(),
        }
    }
}

/// The baked part's key: the cell whose id-51 set is in force (`None` before
/// any camera cell with a set), lead L and how drawn cells demand.
type DemandKey = (Option<u32>, u32, DrawnDemand);

/// A streamed level's probe residency. Wgpu-free: it decides which probes
/// each pool holds and in what order they evict; slot choice stays with the
/// slot map, which takes the lowest free slot.
#[derive(Debug)]
pub(crate) struct ProbeResidencyController {
    pub(super) tables: ProbeLevelTables,
    scratch: DemandScratch,
    pub(super) demand: PerClass<ClassDemand>,
    pub(super) residency: PerClass<ClassResidency>,
    key: Option<DemandKey>,
    /// The main view's drawn cells at the latest recompute; `None` before
    /// the first, an empty list for `DrawAll` with `last_draw_all` set.
    last_drawn: Option<Vec<u32>>,
    last_draw_all: bool,
    #[cfg(test)]
    recomputes: u64,
    pub(super) now: f64,
    last_time: Option<f64>,
    #[cfg(test)]
    miss_epoch: u32,
    full_demand: bool,
    demand_updated: bool,
}

impl ProbeResidencyController {
    pub(crate) fn new(tables: ProbeLevelTables) -> Self {
        let probe_count = tables.probe_count();
        Self {
            scratch: DemandScratch::new(probe_count),
            demand: PerClass {
                water: ClassDemand::new(probe_count),
                world: ClassDemand::new(probe_count),
            },
            residency: PerClass {
                water: ClassResidency::new(probe_count),
                world: ClassResidency::new(probe_count),
            },
            tables,
            key: None,
            last_drawn: None,
            last_draw_all: false,
            #[cfg(test)]
            recomputes: 0,
            now: 0.0,
            last_time: None,
            // Per-probe epochs start at 0, so a first miss never reads as
            // continuing an episode from the epoch before.
            #[cfg(test)]
            miss_epoch: 1,
            full_demand: false,
            demand_updated: false,
        }
    }

    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn tables(&self) -> &ProbeLevelTables {
        &self.tables
    }

    /// While true (Settling, capture's preload) every visibility path
    /// demands the main view's drawn probes as `Visible`.
    pub(crate) fn set_full_demand(&mut self, full_demand: bool) {
        self.full_demand = full_demand;
    }

    /// Starts on the cell an earlier controller of the level held, for a caller
    /// that keeps none from view to view. Only a view with no camera cell of its
    /// own reads it.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn hold_cell(&mut self, cell: Option<u32>, lead: u32) {
        self.key = cell.map(|cell| (Some(cell), lead, DrawnDemand::Held));
    }

    /// The cell whose id-51 set is in force; `None` before any camera cell with
    /// a set.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn held_cell(&self) -> Option<u32> {
        self.key.and_then(|(cell, _, _)| cell)
    }

    /// Applies one frame. Demand recomputes only when the cell whose id-51
    /// set is in force, L, the path's drawn rule or the main view's drawn
    /// cells change; time alone moves only hysteresis, which runs from when
    /// a probe left demand.
    pub(crate) fn update(
        &mut self,
        frame: ProbeDemandFrame<'_>,
        monotonic_seconds: f64,
    ) -> Result<(), ProbeStreamingError> {
        if !monotonic_seconds.is_finite()
            || monotonic_seconds < 0.0
            || self.last_time.is_some_and(|last| monotonic_seconds < last)
        {
            return Err(ProbeStreamingError::NonMonotonicTime);
        }
        self.last_time = Some(monotonic_seconds);
        self.now = monotonic_seconds;
        let cells = frame.cells;
        let cell_count = self.tables.cell_count();
        if cells.residency_set.camera_cell_count() != cell_count {
            return Err(ProbeStreamingError::Frame(format!(
                "id 51 covers {} cells, the level {cell_count}",
                cells.residency_set.camera_cell_count()
            )));
        }
        if cells.camera_cell as usize >= cell_count {
            return Err(ProbeStreamingError::Frame(format!(
                "camera cell {} is past the {cell_count} cells",
                cells.camera_cell
            )));
        }
        let path = cells.path_demand();
        if path == PathDemand::Hold {
            // An empty world draws nothing and reads nothing.
            #[cfg(test)]
            for class in ReflectionProbeClass::ALL {
                self.residency[class].counters.last_frame_drawn_not_resident = 0;
            }
            self.demand_updated = true;
            return Ok(());
        }
        // A solid or exterior camera cell with no baked set keeps the held
        // cell; before any is held there is none, never the solid cell itself,
        // whose box would make every world probe reflect.
        let baked_cell = if path == PathDemand::CameraSetOrHold
            && cells
                .residency_set
                .entries_for(cells.camera_cell as usize)
                .is_empty()
        {
            self.key.and_then(|(held, _, _)| held)
        } else {
            Some(cells.camera_cell)
        };
        let drawn_demand = if self.full_demand || path == PathDemand::PortalWalk {
            DrawnDemand::Visible
        } else {
            DrawnDemand::Held
        };
        let key = (baked_cell, cells.lead, drawn_demand);
        if self.key != Some(key) || self.drawn_changed(frame.main_view_cells) {
            let horizon_changed = self
                .key
                .is_none_or(|(cell, lead, _)| (cell, lead) != (baked_cell, cells.lead));
            self.key = Some(key);
            self.remember_drawn(frame.main_view_cells);
            self.recompute(
                &DemandInputs {
                    residency_set: cells.residency_set,
                    baked_cell,
                    lead: cells.lead,
                    drawn: frame.main_view_cells,
                    drawn_demand,
                },
                horizon_changed,
            );
        }
        self.stamp_drawn();
        self.demand_updated = true;
        Ok(())
    }

    fn drawn_changed(&self, drawn: &VisibleCells) -> bool {
        match (&self.last_drawn, drawn) {
            (None, _) => true,
            (Some(_), VisibleCells::DrawAll) => !self.last_draw_all,
            (Some(last), VisibleCells::Culled(cells)) => self.last_draw_all || last != cells,
        }
    }

    /// Keeps the drawn cells for the next comparison, reusing the buffer.
    fn remember_drawn(&mut self, drawn: &VisibleCells) {
        let last = self.last_drawn.get_or_insert_with(Vec::new);
        last.clear();
        self.last_draw_all = match drawn {
            VisibleCells::DrawAll => true,
            VisibleCells::Culled(cells) => {
                last.extend_from_slice(cells);
                false
            }
        };
    }

    fn recompute(&mut self, inputs: &DemandInputs<'_>, horizon_changed: bool) {
        #[cfg(test)]
        {
            self.recomputes += 1;
        }
        self.scratch.gather(&self.tables, inputs);
        for class in ReflectionProbeClass::ALL {
            let demand = &mut self.demand[class];
            let residency = &mut self.residency[class];
            demand.rebuild(
                &self.tables,
                class,
                &self.scratch,
                inputs,
                &residency.planned,
            );
            demand.admit(self.tables.slots(class));
            if horizon_changed {
                residency.suppressed.fill(false);
            } else {
                // Suppression holds the band only: a yielded probe that turns
                // mandatory (drawn, pinned or within L) is read again at once.
                for &probe in demand.demanded() {
                    if demand
                        .directive(probe)
                        .is_some_and(|d| d.tier.is_mandatory())
                    {
                        residency.suppressed[probe as usize] = false;
                    }
                }
            }
            for &probe in &residency.planned_ids {
                let left = &mut residency.left_demand_at[probe as usize];
                if demand.directive(probe).is_some() {
                    *left = None;
                } else if left.is_none() {
                    *left = Some(self.now);
                }
            }
            let refused = demand.refused().count();
            #[cfg(test)]
            {
                residency.counters.refused = refused as u32;
            }
            let slots = self.tables.slots(class);
            let Some(cell) = inputs.baked_cell else {
                // No camera cell's fit set is in force, so the bound is not
                // what overflowed; and with no cell's bounds for the
                // reflection distance, no world probe is demanded (never the
                // camera point). Water refuses or world goes undemanded,
                // never both in one class.
                let undemanded = demand.undemanded_without_cell();
                if (refused > 0 || undemanded > 0) && !residency.no_cell_warned {
                    residency.no_cell_warned = true;
                    if refused > 0 {
                        log::warn!(
                            "[Probe streaming] with no camera cell yet (solid or exterior), the \
                             {class} pool's {slots} slots refuse {refused} probe(s); they draw \
                             unbound"
                        );
                    }
                    if undemanded > 0 {
                        log::warn!(
                            "[Probe streaming] with no camera cell yet (solid or exterior), \
                             {undemanded} drawn {class} probe(s) are not demanded (an upper \
                             bound on those drawing unbound: the reflection distance needs a \
                             camera cell's bounds); they stay undemanded until the camera \
                             enters a cell"
                        );
                    }
                }
                continue;
            };
            if refused > 0 && !residency.refusal_warned {
                residency.refusal_warned = true;
                let in_fit = demand
                    .refused()
                    .filter(|&probe| demand.directive(probe).is_some_and(|d| d.in_fit))
                    .count();
                if in_fit > 0 {
                    log::warn!(
                        "[Probe streaming] the {class} pool's {slots} slots cannot hold camera \
                         cell {cell}'s fit set: {refused} probe(s) refused as misses, {in_fit} \
                         of them in the fit set; the level's {class} bound is past its pool"
                    );
                } else {
                    log::warn!(
                        "[Probe streaming] the {class} pool's {slots} slots refuse {refused} \
                         drawn probe(s) outside camera cell {cell}'s fit set; they draw unbound"
                    );
                }
            }
        }
    }

    /// Stamps drawn probes' recency for eviction order.
    fn stamp_drawn(&mut self) {
        for class in ReflectionProbeClass::ALL {
            let residency = &mut self.residency[class];
            for &probe in self.demand[class].drawn() {
                residency.last_drawn_at[probe as usize] = self.now;
            }
        }
        #[cfg(test)]
        self.count_misses();
    }

    /// In play, counts misses: a drawn probe of its class not landed. A
    /// world probe past the reflection distance is not drawn at weight, so
    /// it never misses.
    #[cfg(test)]
    fn count_misses(&mut self) {
        let counting = !self.full_demand;
        if counting {
            self.miss_epoch = self.miss_epoch.wrapping_add(1);
        }
        for class in ReflectionProbeClass::ALL {
            let residency = &mut self.residency[class];
            let mut not_resident = 0u32;
            for &probe in self.demand[class].drawn() {
                let probe = probe as usize;
                if !counting || residency.landed[probe] {
                    continue;
                }
                not_resident += 1;
                if residency.miss_epoch[probe] != self.miss_epoch.wrapping_sub(1) {
                    residency.counters.misses += 1;
                }
                residency.miss_epoch[probe] = self.miss_epoch;
            }
            residency.counters.last_frame_drawn_not_resident = not_resident;
        }
    }

    /// The class's read targets with their live drain class, for the
    /// resource's target set: every admitted probe not yielded, planned or
    /// not.
    pub(crate) fn target_classes(
        &self,
        class: ReflectionProbeClass,
    ) -> impl Iterator<Item = (u32, DrainClass)> + '_ {
        self.demand[class]
            .admitted()
            .iter()
            .filter_map(move |&probe| Some((probe, self.target(class, probe)?.drain_class)))
    }

    /// An admitted, unyielded probe's rank inputs; `None` for any other.
    pub(crate) fn target(&self, class: ReflectionProbeClass, probe: u32) -> Option<ProbeTarget> {
        let demand = &self.demand[class];
        demand.admitted_at(probe)?;
        if self.residency[class].suppressed[probe as usize] {
            return None;
        }
        let directive = demand.directive(probe)?;
        Some(ProbeTarget {
            drain_class: directive.tier.drain_class()?,
            priority: u32::from(directive.priority),
            lead: directive.lead,
        })
    }

    /// Targets still to read, in capacity order: what the session requests.
    pub(crate) fn wanted(&self, class: ReflectionProbeClass) -> impl Iterator<Item = u32> + '_ {
        let residency = &self.residency[class];
        self.demand[class]
            .admitted()
            .iter()
            .copied()
            .filter(|&probe| {
                !residency.planned[probe as usize] && !residency.suppressed[probe as usize]
            })
    }

    /// Whether the plan gives `probe` a slot, landed or not.
    pub(crate) fn is_planned(&self, class: ReflectionProbeClass, probe: u32) -> bool {
        self.residency[class]
            .planned
            .get(probe as usize)
            .copied()
            .unwrap_or(false)
    }

    /// Whether `probe`'s entry is written, so frames draw it.
    #[cfg(test)]
    pub(crate) fn is_landed(&self, class: ReflectionProbeClass, probe: u32) -> bool {
        self.residency[class]
            .landed
            .get(probe as usize)
            .copied()
            .unwrap_or(false)
    }

    /// The renderer wrote `probe`'s map entry: its batch landed while it
    /// still held its slot.
    pub(crate) fn mark_landed(&mut self, class: ReflectionProbeClass, probe: u32) {
        let residency = &mut self.residency[class];
        let planned = residency.planned.get(probe as usize) == Some(&true);
        debug_assert!(planned, "{class} probe {probe} landed unplanned");
        if planned {
            residency.landed[probe as usize] = true;
        }
    }

    /// Probes the class's pool draws.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn landed_count(&self, class: ReflectionProbeClass) -> usize {
        let residency = &self.residency[class];
        residency
            .planned_ids
            .iter()
            .filter(|&&probe| residency.landed[probe as usize])
            .count()
    }

    /// The class's probe tier as of the latest recompute.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn tier(&self, class: ReflectionProbeClass, probe: u32) -> Option<ProbeTier> {
        self.demand[class]
            .directive(probe)
            .map(|directive| directive.tier)
    }

    /// Mandatory probes the pool refuses as misses, in capacity order.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn refused(&self, class: ReflectionProbeClass) -> Vec<u32> {
        self.demand[class].refused().collect()
    }

    /// The class's settle set, ascending: the presented pose's mandatory
    /// probes, every drawn probe among them; world probes past the
    /// reflection distance are never in it.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn settle_set(&self, class: ReflectionProbeClass) -> Vec<u32> {
        let demand = &self.demand[class];
        let mut set: Vec<u32> = demand
            .demanded()
            .iter()
            .copied()
            .filter(|&probe| {
                demand
                    .directive(probe)
                    .is_some_and(|d| d.tier.is_mandatory())
            })
            .collect();
        set.sort_unstable();
        set
    }

    /// Settle-set probes of both classes, landed or not; `None` before the
    /// first update.
    pub(crate) fn settle_set_size(&self) -> Option<usize> {
        self.demand_updated.then(|| {
            ReflectionProbeClass::ALL
                .into_iter()
                .map(|class| {
                    let demand = &self.demand[class];
                    demand
                        .demanded()
                        .iter()
                        .filter(|&&probe| {
                            demand
                                .directive(probe)
                                .is_some_and(|d| d.tier.is_mandatory())
                        })
                        .count()
                })
                .sum()
        })
    }

    /// Settle-set probes not yet landed, both classes; `None` before the
    /// first update. One planned whose batch is still out counts here. A
    /// probe its pool refuses counts as settled: it reveals with the miss
    /// policy.
    pub(crate) fn unsettled(&self) -> Option<usize> {
        self.demand_updated.then(|| {
            ReflectionProbeClass::ALL
                .into_iter()
                .map(|class| {
                    let demand = &self.demand[class];
                    demand
                        .admitted()
                        .iter()
                        .filter(|&&probe| {
                            demand
                                .directive(probe)
                                .is_some_and(|d| d.tier.is_mandatory())
                                && !self.residency[class].landed[probe as usize]
                        })
                        .count()
                })
                .sum()
        })
    }

    /// World probes in drawn cells the latest recompute left undemanded for
    /// want of a camera cell (a first frame in a solid or exterior cell): an
    /// upper bound on those drawing unbound where all-resident draws them,
    /// since the reflection-distance test needs the cell's bounds.
    #[cfg(any(test, feature = "capture"))]
    pub(crate) fn undemanded_without_cell(&self) -> usize {
        self.demand[ReflectionProbeClass::World].undemanded_without_cell()
    }

    #[cfg(test)]
    pub(crate) fn counters(&self, class: ReflectionProbeClass) -> ProbeResidencyCounters {
        self.residency[class].counters
    }

    /// Demand recomputes since the controller was built.
    #[cfg(test)]
    pub(crate) fn recomputes(&self) -> u64 {
        self.recomputes
    }
}

/// A planned probe's hysteresis has run out at `now`.
pub(super) fn hysteresis_expired(left_demand_at: Option<f64>, now: f64) -> bool {
    left_demand_at.is_some_and(|left| now - left >= PROBE_HYSTERESIS_SECONDS)
}
