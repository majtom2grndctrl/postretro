//! The SH drain's frame-thread CPU split by phase, and its counted facts,
//! read by camera-route playback before and after each frame.
//! See: context/lib/rendering_pipeline.md §12 (Camera-Route Playback)

use std::time::Instant;

use super::drain_limits::LimitedStep;
use super::placement_split::PlacementSplit;
use super::waiting_budget::{FixedWorkClock, ShBudgetInForce};
use crate::render::uploads::stream_landing::LandedSlices;

/// Where an SH drain's frame-thread CPU goes. The phases are exclusive: the
/// meter charges every moment of an open drain to exactly one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShDrainPhase {
    /// Batch validation, the target transition, and a replacement clear's
    /// record building, its first request's included. Each request a clear
    /// sends counts in `StreamSend`.
    Targets,
    /// Publishing installs whose compose ran: their words and moment texels,
    /// packed into the drain's first batch when no eviction shares it.
    Promotion,
    /// An eviction's release of words, rows, nodes and references, its
    /// row-pair clears named included.
    EvictionBookkeeping,
    /// An eviction's packing into its batch: zeroed words and moment
    /// texels recorded and captured, released mover-channel cells. A batch's words and
    /// texels pack once, promoted ones included when an eviction shares it.
    EvictionPacking,
    /// An install's placement: row headers read, addresses, references,
    /// every check that can refuse it and the compose words it publishes,
    /// victims walked and capacity checked for it included.
    InstallPlacement,
    /// A request handed to the stream thread: its job queued, its targets
    /// taken, and the moment texels it writes noted for a frame rewrite. A
    /// replacement clear's requests and a growth's slices count here too.
    StreamSend,
    /// A batch's staging buffer taken from the pool, or created. Since the
    /// write stream, the stream thread's: no SH drain charges it.
    StagingAcquire,
    /// A batch's bytes copied into the mapped staging buffer (stream thread).
    StagingCopy,
    /// A batch's copy commands recorded into its encoder (stream thread).
    CopyRecording,
    /// (Stream thread.)
    EncoderFinish,
    /// Landing: built slices submitted in order, with the per-frame upload
    /// batch the queue flushes ahead of the drain's first submit, and the
    /// wait capture's synchronous landing makes on the stream thread.
    Submit,
    /// What landed requests make true: installs committed to compose,
    /// rewritten texels queued again, landed batches counted and returned
    /// scratch kept.
    StreamLand,
    /// Each ready payload the drain does not place, dropped. (A placed
    /// payload drops on the stream thread once built; staging goes back to
    /// its pool there.)
    Release,
    /// A pool growth's frame-thread work: a retired generation's release,
    /// the ask's sizing request, a returned size, the generation asked of
    /// the upload thread and taken on arrival, each slice's walk, and the
    /// swap. Capture's synchronous growth sizes, creates, copies and submits
    /// here whole. A slice's send counts in `StreamSend`.
    PoolGrowth,
    /// The mover depth live tiles and every tile-reference texel they queue,
    /// with the flush's own upload batch: the frame entry's, after the drain
    /// closed.
    MoverDepthTiles,
    /// Dev-tools diagnostics the drain runs on the frame thread: formatting
    /// the `[SH placement split]` and `[SH eviction split]` lines, which a
    /// logging thread writes (`split_log.rs`), and the probe readback's
    /// reconcile. Absent without `dev-tools`.
    Diagnostics,
    /// The rest of an open drain: budget and landing bookkeeping, the pool
    /// high-water and the whole-map check.
    Other,
}

impl ShDrainPhase {
    pub const COUNT: usize = 17;
    pub const ALL: [Self; Self::COUNT] = [
        Self::Targets,
        Self::Promotion,
        Self::EvictionBookkeeping,
        Self::EvictionPacking,
        Self::InstallPlacement,
        Self::StreamSend,
        Self::StagingAcquire,
        Self::StagingCopy,
        Self::CopyRecording,
        Self::EncoderFinish,
        Self::Submit,
        Self::StreamLand,
        Self::Release,
        Self::PoolGrowth,
        Self::MoverDepthTiles,
        Self::Diagnostics,
        Self::Other,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Targets => "targets",
            Self::Promotion => "promotion",
            Self::EvictionBookkeeping => "eviction_bookkeeping",
            Self::EvictionPacking => "eviction_packing",
            Self::InstallPlacement => "install_placement",
            Self::StreamSend => "stream_send",
            Self::StagingAcquire => "staging_acquire",
            Self::StagingCopy => "staging_copy",
            Self::CopyRecording => "copy_recording",
            Self::EncoderFinish => "encoder_finish",
            Self::Submit => "submit",
            Self::StreamLand => "stream_land",
            Self::Release => "release",
            Self::PoolGrowth => "pool_growth",
            Self::MoverDepthTiles => "mover_depth_tiles",
            Self::Diagnostics => "diagnostics",
            Self::Other => "other",
        }
    }

    /// One of the steps the drain's time budget bounds: promotion, eviction
    /// and placement. The rest of the drain is SH's fixed work.
    pub const fn is_budgeted(self) -> bool {
        matches!(
            self,
            Self::Promotion
                | Self::EvictionBookkeeping
                | Self::EvictionPacking
                | Self::InstallPlacement
        )
    }
}

/// Cumulative SH drain facts of one streamed level: what its drains evicted,
/// released, staged and installed, and the nanoseconds each phase took while
/// CPU timing was on. A reader differences two reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShDrainCounters {
    pub evicted_clusters: u64,
    /// Probe words whose last reference left: zeroed and unpublished.
    pub released_words: u64,
    /// Sparse rows whose last reference left, each clearing its row pair.
    pub released_rows: u64,
    /// Bytes the SH write stream's slices staged, and their copy commands,
    /// each slice counted in the drain that submits it. The mover depth-tile
    /// flush writes through the frame's own upload and is not counted.
    pub staged_bytes: u64,
    pub copy_commands: u64,
    /// Ready clusters placed: addresses taken, every check made, the request
    /// sent. Charged to admission in this drain.
    pub placed_clusters: u64,
    /// Their decoded payload bytes, the unit admission charges.
    pub placed_bytes: u64,
    /// Placed clusters installed: the last of their batch landed. A drain
    /// installs what earlier drains placed, or what it placed itself when
    /// its batch lands at once.
    pub installed_clusters: u64,
    /// Their decoded payload bytes.
    pub installed_bytes: u64,
    /// Batches whose last slice landed: built on the stream thread.
    pub stream_batches: u64,
    /// Those batches' build time on the stream thread, nanoseconds: their
    /// staging acquisition, copy into staging, copy recording and encoder
    /// finish, none of it the frame thread's.
    pub stream_build_ns: u64,
    /// Those batches' staged bytes, each batch whole: what their build time
    /// built, for build time per byte. `staged_bytes` counts the same bytes
    /// slice by slice, where each lands.
    pub stream_batch_bytes: u64,
    /// Slices with GPU work the drains submitted, a batch's slices counted
    /// in the drain each lands, whether or not it is the batch's last.
    pub slices_landed: u64,
    /// Drains that ended with a request out: sent by that drain or an
    /// earlier one, its batch building, waiting to build, or built with
    /// slices still to land.
    pub drains_with_batch_out: u64,
    /// The stream thread's time building this level's batches so far, a
    /// build still running counted to the moment of the read. Unlike
    /// `stream_build_ns` it grows while the build runs, not when its batch
    /// lands, so two reads around a frame say how long the stream thread
    /// built during it.
    pub stream_busy_ns: u64,
    /// Pool growths asked: a mandatory install found room only past the
    /// pool's size, with no growth open.
    pub growths_asked: u64,
    /// Pool growths swapped in, each in the drain its last slice lands in.
    pub growths_swapped: u64,
    /// Dense slots and sparse rows a growth's slices copied into its new
    /// generation, counted in the drain each slice lands, as staged bytes
    /// are.
    pub growth_slots_copied: u64,
    pub growth_rows_copied: u64,
    /// Bytes of a growth's new generation the upload thread zeroed, counted
    /// in the drain that took its report.
    pub growth_zeroed_bytes: u64,
    pub phase_ns: [u64; ShDrainPhase::COUNT],
    /// Drains in which a counted ceiling stopped each limited step, with
    /// work left, before the clock did.
    pub ceiling_stops: [u64; LimitedStep::COUNT],
    /// What the latest drain ran under (the waiting budget); `None` before
    /// the first drain and when the latest drain ran unlimited (Settling,
    /// capture's synchronous path). A gauge: a difference keeps the later.
    pub budget: Option<ShBudgetInForce>,
}

impl ShDrainCounters {
    /// The work done after `before`: each count's difference.
    pub fn since(self, before: Self) -> Self {
        Self {
            evicted_clusters: self
                .evicted_clusters
                .saturating_sub(before.evicted_clusters),
            released_words: self.released_words.saturating_sub(before.released_words),
            released_rows: self.released_rows.saturating_sub(before.released_rows),
            staged_bytes: self.staged_bytes.saturating_sub(before.staged_bytes),
            copy_commands: self.copy_commands.saturating_sub(before.copy_commands),
            placed_clusters: self.placed_clusters.saturating_sub(before.placed_clusters),
            placed_bytes: self.placed_bytes.saturating_sub(before.placed_bytes),
            installed_clusters: self
                .installed_clusters
                .saturating_sub(before.installed_clusters),
            installed_bytes: self.installed_bytes.saturating_sub(before.installed_bytes),
            stream_batches: self.stream_batches.saturating_sub(before.stream_batches),
            stream_build_ns: self.stream_build_ns.saturating_sub(before.stream_build_ns),
            stream_batch_bytes: self
                .stream_batch_bytes
                .saturating_sub(before.stream_batch_bytes),
            slices_landed: self.slices_landed.saturating_sub(before.slices_landed),
            drains_with_batch_out: self
                .drains_with_batch_out
                .saturating_sub(before.drains_with_batch_out),
            stream_busy_ns: self.stream_busy_ns.saturating_sub(before.stream_busy_ns),
            growths_asked: self.growths_asked.saturating_sub(before.growths_asked),
            growths_swapped: self.growths_swapped.saturating_sub(before.growths_swapped),
            growth_slots_copied: self
                .growth_slots_copied
                .saturating_sub(before.growth_slots_copied),
            growth_rows_copied: self
                .growth_rows_copied
                .saturating_sub(before.growth_rows_copied),
            growth_zeroed_bytes: self
                .growth_zeroed_bytes
                .saturating_sub(before.growth_zeroed_bytes),
            phase_ns: std::array::from_fn(|phase| {
                self.phase_ns[phase].saturating_sub(before.phase_ns[phase])
            }),
            ceiling_stops: std::array::from_fn(|step| {
                self.ceiling_stops[step].saturating_sub(before.ceiling_stops[step])
            }),
            budget: self.budget,
        }
    }

    pub fn phase(&self, phase: ShDrainPhase) -> u64 {
        self.phase_ns[phase as usize]
    }
}

/// The drain's phase clock and fact counters. Counts accumulate in every
/// drain. Phase time accumulates only between `open(true)` and `close`.
/// Untimed, the meter reads the clock only for SH's fixed work: as a drain
/// opens and closes, and as a budgeted step starts or stops running (with
/// `dev-tools`, the placement split reads one as `install_placement` starts
/// and stops).
#[derive(Debug)]
pub(in crate::render) struct ShDrainMeter {
    /// When the running phase's segment began; `None` while closed or untimed.
    since: Option<Instant>,
    current: ShDrainPhase,
    /// While pinned, `enter` charges and switches nothing: the pinned phase
    /// takes the time of everything nested inside it.
    pins: u32,
    counters: ShDrainCounters,
    /// `install_placement` split into its steps (`placement_split.rs`): the
    /// meter starts and stops its clock as that phase starts and stops
    /// running. Empty without `dev-tools`.
    pub(super) placement: PlacementSplit,
    /// SH's fixed work per drain, timed whether or not CPU timing is on: the
    /// waiting budget reads it (`waiting_budget.rs`).
    pub(super) fixed: FixedWorkClock,
    /// What the drain landed since it opened.
    landed: LandedSlices,
}

impl Default for ShDrainMeter {
    fn default() -> Self {
        Self {
            since: None,
            current: ShDrainPhase::Other,
            pins: 0,
            counters: ShDrainCounters::default(),
            placement: PlacementSplit::default(),
            fixed: FixedWorkClock::default(),
            landed: LandedSlices::default(),
        }
    }
}

impl ShDrainMeter {
    /// Begin one drain's split; `timed` is the CPU timing gate.
    pub(in crate::render) fn open(&mut self, timed: bool) {
        let previous = self.current;
        let now = Instant::now();
        self.since = timed.then_some(now);
        self.current = ShDrainPhase::Other;
        self.pins = 0;
        self.fixed.open(now);
        self.landed = LandedSlices::default();
        self.switch_placement(previous, self.since);
    }

    /// Go on with the last drain's split for the frame's mover depth write:
    /// SH's fixed work, added to that drain's and charged whole to
    /// `MoverDepthTiles`. [`Self::close`] ends it.
    pub(in crate::render) fn reopen_for_mover_depth(&mut self, timed: bool) {
        let now = Instant::now();
        self.since = timed.then_some(now);
        self.current = ShDrainPhase::MoverDepthTiles;
        self.pins = 1;
        self.fixed.reopen(now);
    }

    /// Charge the running segment and stop the clock.
    pub(in crate::render) fn close(&mut self) {
        let now = self.charge();
        self.fixed.close(now.unwrap_or_else(Instant::now));
        self.since = None;
        self.pins = 0;
        #[cfg(feature = "dev-tools")]
        if self.current == ShDrainPhase::InstallPlacement {
            self.placement.pause(now);
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = now;
    }

    /// Charge the running segment to the running phase, then run `phase`.
    /// Returns the phase that was running, so a nested step can resume it.
    pub(in crate::render) fn enter(&mut self, phase: ShDrainPhase) -> ShDrainPhase {
        let now = self.charge();
        let previous = self.current;
        if self.pins == 0 {
            self.current = phase;
        }
        self.fixed.switch(self.current.is_budgeted(), || {
            now.unwrap_or_else(Instant::now)
        });
        self.switch_placement(previous, now);
        previous
    }

    /// Start or stop the placement split's clock when `install_placement`
    /// starts or stops running, at the meter's own read `now` when timed, so
    /// the split's steps sum to the phase.
    fn switch_placement(&mut self, previous: ShDrainPhase, now: Option<Instant>) {
        #[cfg(feature = "dev-tools")]
        {
            let placing = ShDrainPhase::InstallPlacement;
            if previous == placing && self.current != placing {
                self.placement.pause(now);
            } else if previous != placing && self.current == placing {
                self.placement.resume(now);
            }
        }
        #[cfg(not(feature = "dev-tools"))]
        let _ = (previous, now);
    }

    /// Run `phase` and charge it everything until the matching `unpin`,
    /// whatever nested steps enter.
    pub(in crate::render) fn pin(&mut self, phase: ShDrainPhase) -> ShDrainPhase {
        let previous = self.enter(phase);
        self.pins += 1;
        previous
    }

    pub(in crate::render) fn unpin(&mut self, resume: ShDrainPhase) {
        self.pins = self.pins.saturating_sub(1);
        self.enter(resume);
    }

    /// Returns the clock read, if the meter is timed.
    fn charge(&mut self) -> Option<Instant> {
        let since = self.since?;
        let now = Instant::now();
        let ns = u64::try_from(now.duration_since(since).as_nanos()).unwrap_or(u64::MAX);
        let total = &mut self.counters.phase_ns[self.current as usize];
        *total = total.saturating_add(ns);
        self.since = Some(now);
        Some(now)
    }

    pub(in crate::render) fn count_eviction(&mut self) {
        self.counters.evicted_clusters += 1;
    }

    pub(in crate::render) fn count_released_words(&mut self, words: u64) {
        self.counters.released_words += words;
    }

    pub(in crate::render) fn count_released_row(&mut self) {
        self.counters.released_rows += 1;
    }

    /// A batch whose last slice the drain submitted: its build time, the
    /// stream thread's, and the bytes it built.
    pub(in crate::render) fn count_landed(
        &mut self,
        batch: crate::render::uploads::stream_landing::LandedBatch,
    ) {
        self.counters.stream_batches += 1;
        self.counters.stream_build_ns += batch.build_nanos;
        self.counters.stream_batch_bytes += batch.bytes;
    }

    /// The slices a landing submitted: those with GPU work, and the bytes
    /// and copies they staged, counted where each lands.
    pub(in crate::render) fn count_slices(&mut self, slices: LandedSlices) {
        self.landed.slices += slices.slices;
        self.landed.bytes += slices.bytes;
        self.landed.copies += slices.copies;
        self.counters.slices_landed += slices.slices;
        self.counters.staged_bytes += slices.bytes;
        self.counters.copy_commands += slices.copies;
    }

    /// What the last drain landed.
    pub(super) fn landed_slices(&self) -> LandedSlices {
        self.landed
    }

    /// A drain ended; `batch_out` when a request had not landed.
    pub(in crate::render) fn count_drain_end(&mut self, batch_out: bool) {
        self.counters.drains_with_batch_out += u64::from(batch_out);
    }

    pub(in crate::render) fn count_placement(&mut self, payload_bytes: u64) {
        self.counters.placed_clusters += 1;
        self.counters.placed_bytes = self.counters.placed_bytes.saturating_add(payload_bytes);
    }

    pub(in crate::render) fn count_install(&mut self, payload_bytes: u64) {
        self.counters.installed_clusters += 1;
        self.counters.installed_bytes = self.counters.installed_bytes.saturating_add(payload_bytes);
    }

    /// A growth slice landed: the dense slots and sparse rows it copied.
    pub(in crate::render) fn count_growth_copies(&mut self, slots: u64, rows: u64) {
        self.counters.growth_slots_copied += slots;
        self.counters.growth_rows_copied += rows;
    }

    /// A growth asked, none being open.
    pub(in crate::render) fn count_growth_ask(&mut self) {
        self.counters.growths_asked += 1;
    }

    /// A growth's generation swapped in.
    pub(in crate::render) fn count_growth_swap(&mut self) {
        self.counters.growths_swapped += 1;
    }

    /// Bytes of a growth's generation the upload thread reported zeroed.
    pub(in crate::render) fn count_growth_zeroed(&mut self, bytes: u64) {
        self.counters.growth_zeroed_bytes += bytes;
    }

    /// One drain's limited steps a count stopped before the clock.
    pub(super) fn note_ceilings(&mut self, at_ceiling: [bool; LimitedStep::COUNT]) {
        for (stops, stopped) in self.counters.ceiling_stops.iter_mut().zip(at_ceiling) {
            *stops += u64::from(stopped);
        }
    }

    /// What this drain runs under, for the playback row.
    pub(in crate::render) fn set_budget(&mut self, budget: Option<ShBudgetInForce>) {
        self.counters.budget = budget;
    }

    #[cfg_attr(not(any(test, feature = "dev-tools")), allow(dead_code))]
    pub(in crate::render) fn counters(&self) -> ShDrainCounters {
        self.counters
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_phase_label_is_distinct_and_its_index_is_its_position() {
        for (index, phase) in ShDrainPhase::ALL.into_iter().enumerate() {
            assert_eq!(phase as usize, index, "{phase:?}");
        }
        let mut labels: Vec<_> = ShDrainPhase::ALL
            .iter()
            .map(|phase| phase.label())
            .collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), ShDrainPhase::COUNT);
    }

    // Untimed, the meter switches phases and counts facts but reads no clock,
    // so a phase's total stays zero however long it runs.
    #[test]
    fn an_untimed_drain_counts_facts_and_charges_no_time() {
        let mut meter = ShDrainMeter::default();
        meter.open(false);
        meter.enter(ShDrainPhase::Targets);
        std::thread::sleep(std::time::Duration::from_millis(2));
        meter.count_eviction();
        meter.count_landed(crate::render::uploads::stream_landing::LandedBatch {
            ticket: 0,
            bytes: 8_192,
            copies: 5,
            build_nanos: 7,
        });
        meter.count_slices(LandedSlices {
            slices: 2,
            bytes: 4_096,
            copies: 3,
        });
        meter.count_drain_end(true);
        meter.count_drain_end(false);
        meter.close();
        let counters = meter.counters();
        assert_eq!(counters.phase_ns, [0; ShDrainPhase::COUNT]);
        assert_eq!(
            (counters.slices_landed, counters.drains_with_batch_out),
            (2, 1)
        );
        assert_eq!(
            (counters.evicted_clusters, counters.staged_bytes),
            (1, 4_096)
        );
        assert_eq!(counters.copy_commands, 3, "copies count per slice");
        assert_eq!((counters.stream_batches, counters.stream_build_ns), (1, 7));
        assert_eq!(
            counters.stream_batch_bytes, 8_192,
            "the batch's whole bytes count apart, where it lands"
        );
    }

    // A pinned phase takes the time of the steps nested inside it, as a
    // session clear's or the mover flush's does; once unpinned, a nested
    // step charges its own phase and the caller's phase resumes.
    #[test]
    fn a_pin_charges_nested_steps_to_the_pinned_phase_and_resumes_after() {
        let mut meter = ShDrainMeter::default();
        meter.open(true);
        let resume = meter.pin(ShDrainPhase::Targets);
        meter.enter(ShDrainPhase::Submit);
        std::thread::sleep(std::time::Duration::from_millis(1));
        meter.enter(ShDrainPhase::Release);
        meter.unpin(resume);
        assert_eq!(meter.counters().phase(ShDrainPhase::Submit), 0);
        assert_eq!(meter.counters().phase(ShDrainPhase::Release), 0);
        assert!(meter.counters().phase(ShDrainPhase::Targets) >= 1_000_000);

        meter.enter(ShDrainPhase::Promotion);
        let resume = meter.enter(ShDrainPhase::Promotion);
        meter.enter(ShDrainPhase::Submit);
        std::thread::sleep(std::time::Duration::from_millis(1));
        meter.enter(resume);
        meter.close();
        assert!(meter.counters().phase(ShDrainPhase::Submit) >= 1_000_000);
        let before = meter.counters();
        meter.enter(ShDrainPhase::Promotion);
        meter.close();
        assert_eq!(meter.counters(), before, "a closed meter charges nothing");
    }

    #[test]
    fn counters_since_difference_every_fact_and_phase() {
        let before = ShDrainCounters {
            evicted_clusters: 2,
            staged_bytes: 100,
            slices_landed: 4,
            drains_with_batch_out: 1,
            stream_busy_ns: 1_000,
            phase_ns: [5; ShDrainPhase::COUNT],
            ..ShDrainCounters::default()
        };
        let mut after = ShDrainCounters {
            evicted_clusters: 5,
            staged_bytes: 400,
            installed_bytes: 9,
            slices_landed: 7,
            drains_with_batch_out: 2,
            stream_busy_ns: 1_250,
            growths_asked: 2,
            growths_swapped: 1,
            growth_slots_copied: 256,
            growth_rows_copied: 40,
            growth_zeroed_bytes: 8 << 20,
            phase_ns: [5; ShDrainPhase::COUNT],
            ..before
        };
        after.phase_ns[ShDrainPhase::Submit as usize] = 12;
        let frame = after.since(before);
        assert_eq!((frame.evicted_clusters, frame.staged_bytes), (3, 300));
        assert_eq!(frame.installed_bytes, 9);
        assert_eq!(
            (
                frame.slices_landed,
                frame.drains_with_batch_out,
                frame.stream_busy_ns
            ),
            (3, 1, 250)
        );
        assert_eq!(frame.growths_asked, 2);
        assert_eq!(
            (
                frame.growths_swapped,
                frame.growth_slots_copied,
                frame.growth_rows_copied,
                frame.growth_zeroed_bytes
            ),
            (1, 256, 40, 8 << 20)
        );
        assert_eq!(frame.phase(ShDrainPhase::Submit), 7);
        assert_eq!(frame.phase(ShDrainPhase::Targets), 0);
    }
}
