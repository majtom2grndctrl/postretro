//! A streamed level whose pools a test shrinks and regrows, driven a frame at
//! a time as play drives it: one drain, one compose, then a reading of what
//! its pools hold (`pool_resize_readback.rs`).
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool; Seam windows)

use std::collections::BTreeSet;
use std::time::Duration;

use super::limit_tests::{finish_retirement, replace_pools};
use super::*;
use crate::render::sh_streaming::compose_plan::ComposePass;
use crate::render::sh_streaming::drain_limits::{DrainCeilings, DrainLimits};
use crate::render::sh_streaming::growth::ledger::GenerationEvent;
use crate::render::sh_streaming::{ShPoolResizeEnd, ShPoolStep, ShPoolStepKind, ShPoolStepStage};
use crate::render::uploads::stream_landing::LandingPolicy;
use postretro_level_format::sh_pool_size::ShPoolBound;
use postretro_level_loader::ShDrainOutcome;

/// Slots of one L0 brick, and of one layer of [`brick_layers`].
pub(super) const BRICK: u32 = 64;
/// Batches, sizes and generations come back this many drains after their
/// request.
const COUNT: u32 = 2;
/// Far more drains than any size change here takes.
const LIMIT: usize = 600;

/// `layers` layers of one L0 brick each.
pub(super) fn brick_layers(layers: u32) -> AtlasShape {
    AtlasShape {
        tiles_per_row: 8,
        tiles_per_layer: BRICK,
        layers,
        slots: BRICK * layers,
    }
}

/// `layers` layers of three rows of four tiles, so a run of eight slots leaves
/// its row, and often its layer.
pub(super) fn split_layers(layers: u32) -> AtlasShape {
    AtlasShape {
        tiles_per_row: 4,
        tiles_per_layer: 12,
        layers,
        slots: 12 * layers,
    }
}

/// Play's ceilings and budget, each read of the clock taking `read_ns`: a step
/// stops part way once a few are read.
pub(super) fn play_limits(read_ns: u64) -> DrainLimits {
    let budget = Duration::from_micros(600);
    DrainLimits::on_test_clock(DrainCeilings::PLAY, budget, read_ns).0
}

pub(super) struct Level {
    pub(super) f: UploadOrderSh,
    pub(super) device: GpuDevice,
    pub(super) queue: UploadQueue,
    /// What the controller holds mandatory and optional.
    pub(super) mandatory: BTreeSet<u32>,
    pub(super) optional: BTreeSet<u32>,
    /// Decoded clusters it offers each drain until one places them.
    pub(super) ready: BTreeSet<u32>,
    pub(super) mask: LightTermMask,
    joining: BTreeSet<u32>,
    leaving: BTreeSet<u32>,
    departing: BTreeSet<u32>,
    /// The last outcome's facts the next hand-off answers.
    held: bool,
    victims_wanted: bool,
    /// Every sparse row's tiles carry a value of their own too: the composed
    /// atlases then hold more than the base.
    pub(super) lit_rows: bool,
    /// What this level's frames compose.
    pub(super) frames: Frames,
}

/// Whether a frame draws the level, and what its compose comes to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Frames {
    Compose,
    /// The device refuses the indirect compose each time.
    Refused,
    /// No frame draws the level, and nothing composes it.
    None,
    /// No frame draws the level: each composes this many row-passes of it.
    Held(usize),
}

impl Level {
    /// `map` over pools of exactly `shape`, sparse families whole, nothing
    /// resident or targeted.
    pub(super) fn new(
        device: &GpuDevice,
        raw: &wgpu::Queue,
        map: SyntheticMap,
        shape: AtlasShape,
        lit_rows: bool,
    ) -> Self {
        Self::on(&FixtureGpu::new(device), raw, map, shape, lit_rows)
    }

    /// [`Self::new`], on passes compiled once for several levels.
    fn on(
        gpu: &FixtureGpu,
        raw: &wgpu::Queue,
        map: SyntheticMap,
        shape: AtlasShape,
        lit_rows: bool,
    ) -> Self {
        let device = &gpu.device;
        let mut f = UploadOrderSh::on(gpu, raw, 128, map, None, None, &[], 0);
        let whole = f
            .state
            .pool_map
            .as_ref()
            .unwrap()
            .families
            .iter()
            .map(|family| {
                let (entries, tiles) = family.whole;
                (family.section_id, (entries + 1, tiles + 2))
            })
            .collect();
        replace_pools(&mut f, device, raw, &device.limits(), shape, &whole);
        f.state.targets.clear();
        Self {
            f,
            device: device.clone(),
            queue: UploadQueue::new(device, raw.clone(), true),
            mandatory: BTreeSet::new(),
            optional: BTreeSet::new(),
            ready: BTreeSet::new(),
            mask: LightTermMask::ALL,
            joining: BTreeSet::new(),
            leaving: BTreeSet::new(),
            departing: BTreeSet::new(),
            held: false,
            victims_wanted: false,
            lit_rows,
            frames: Frames::Compose,
        }
    }

    /// `installed` in and out again in turn, `kept` left resident and
    /// mandatory: an earlier frame's work, landed at once. Then the stream
    /// lands at the fixed count.
    pub(super) fn settle(&mut self, installed: &[u32], kept: &[u32]) {
        self.f.state.set_landing_policy(LandingPolicy::Synchronous);
        for &cluster in installed {
            self.want(cluster);
            self.step();
        }
        self.step();
        for &cluster in installed {
            if !kept.contains(&cluster) {
                self.leave(cluster);
            }
        }
        self.step();
        self.step();
        assert!(self.ready.is_empty(), "every settled cluster placed");
        assert_eq!(self.f.state.sampleable, kept.iter().copied().collect());
        finish_retirement(&mut self.f, &self.device);
        self.f
            .state
            .set_landing_policy(LandingPolicy::FixedCount(COUNT));
    }

    /// `cluster` turns mandatory, its chunk decoded unless it is resident.
    pub(super) fn want(&mut self, cluster: u32) {
        self.optional.remove(&cluster);
        self.mandatory.insert(cluster);
        self.target(cluster);
    }

    /// `cluster` turns optional, its chunk decoded unless it is resident.
    pub(super) fn hint(&mut self, cluster: u32) {
        self.mandatory.remove(&cluster);
        self.optional.insert(cluster);
        self.target(cluster);
    }

    fn target(&mut self, cluster: u32) {
        self.leaving.remove(&cluster);
        self.departing.remove(&cluster);
        if !self.f.state.targets.contains(&cluster) {
            self.joining.insert(cluster);
        }
        if !self.f.state.installed.contains_key(&cluster) {
            self.ready.insert(cluster);
        }
    }

    /// `cluster` leaves the targets; the controller evicts it.
    pub(super) fn leave(&mut self, cluster: u32) {
        self.mandatory.remove(&cluster);
        self.optional.remove(&cluster);
        self.ready.remove(&cluster);
        self.joining.remove(&cluster);
        if self.f.state.targets.contains(&cluster) {
            self.leaving.insert(cluster);
        }
        self.departing.insert(cluster);
    }

    /// One frame: the drain, the compose, and what the frame would sample.
    pub(super) fn step(&mut self) -> ShDrainOutcome {
        let outcome = self.drain();
        self.compose();
        self.check();
        outcome
    }

    /// The hand-off play's controller would make, and what it would do with
    /// the answer.
    pub(super) fn drain(&mut self) -> ShDrainOutcome {
        // Whatever left while it was wanted is read again.
        for cluster in self.mandatory.iter().chain(&self.optional) {
            if !self.f.state.installed.contains_key(cluster) {
                self.ready.insert(*cluster);
            }
        }
        let offered: Vec<u32> = if self.held {
            Vec::new()
        } else {
            // Mandatory first, as the controller orders them.
            let (first, rest): (Vec<u32>, Vec<u32>) = self
                .ready
                .iter()
                .copied()
                .partition(|cluster| self.mandatory.contains(cluster));
            first.into_iter().chain(rest).collect()
        };
        self.enter_frames();
        let joining = std::mem::take(&mut self.joining);
        let leaving = std::mem::take(&mut self.leaving);
        // The payload reads the state's own tables, so none changes yet.
        let ready = offered.iter().map(|&id| self.prepared(id)).collect();
        let names_victims = self.victims_wanted || offered.iter().any(|id| self.is_mandatory(*id));
        let victims = if names_victims && !self.mandatory.is_empty() {
            self.optional
                .iter()
                .copied()
                .filter(|id| self.f.state.sampleable.contains(id))
                .collect()
        } else {
            Vec::new()
        };
        let installed = &self.f.state.installed;
        self.departing.retain(|id| installed.contains_key(id));
        let batch = ShDrainBatch {
            generation: self.f.state.generation,
            content_tag: self.f.state.content_tag,
            target_add: joining.into_iter().collect(),
            target_remove: leaving.into_iter().collect(),
            evictions: self.departing.iter().copied().collect(),
            mandatory: self.mandatory.iter().copied().collect(),
            victims,
            ready,
            ..ShDrainBatch::default()
        };
        let outcome = self
            .f
            .state
            .drain(
                &self.device,
                &self.queue,
                &mut self.f.sh,
                &self.f.weights,
                batch,
            )
            .expect("the SH drain runs");
        for placed in &outcome.placed {
            self.ready.remove(placed);
        }
        // One stopped part-way finishes unasked.
        for leaving in &outcome.evicting {
            self.departing.remove(leaving);
        }
        for gone in &outcome.evicted {
            self.departing.remove(gone);
            // A capacity victim leaves the targets until the view moves.
            if self.optional.remove(gone) {
                self.leaving.insert(*gone);
            }
        }
        for refused in &outcome.pool_refused {
            self.leave(*refused);
        }
        self.held = outcome.pool_held;
        self.victims_wanted = outcome.victims_wanted;
        outcome
    }

    /// Hold the level, or publish one that was held, as [`Self::frames`] says.
    fn enter_frames(&mut self) {
        let state = &mut self.f.state;
        match self.frames {
            Frames::Compose | Frames::Refused => {
                if state.compose_pace.is_held() {
                    state.enter_play();
                }
            }
            Frames::None => state.hold_compose(),
            Frames::Held(_) => {
                state.hold_compose();
                state.frame_held();
            }
        }
    }

    fn is_mandatory(&self, cluster: u32) -> bool {
        self.mandatory.contains(&cluster)
    }

    /// Compose what changed under [`Self::mask`], as play does, and finish it
    /// on the GPU.
    pub(super) fn compose(&mut self) {
        let drawn = FrameRows::Drawn {
            gated: true,
            whole: false,
        };
        let (rows, refused): (_, &[_]) = match self.frames {
            Frames::Compose => (drawn, &[]),
            Frames::Refused => (drawn, &[ComposePass::Indirect]),
            Frames::None => return,
            Frames::Held(row_passes) => (FrameRows::Held { row_passes }, &[]),
        };
        self.f.state.fail_compose_passes(refused);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let light = FrameLight::overridden(self.mask, self.f.state.direct_compose_required);
        let passes =
            self.f
                .record_lit_compose(&self.device, &self.queue, &mut encoder, &light, rows);
        let composed = passes.iter().all(Result::is_ok);
        assert!(composed || self.frames == Frames::Refused, "{passes:?}");
        self.queue.submit([encoder.finish()]);
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
    }

    /// Frames until `done`, each checked.
    pub(super) fn step_until(
        &mut self,
        what: &str,
        mut done: impl FnMut(&mut Self, &ShDrainOutcome) -> bool,
    ) {
        for _ in 0..LIMIT {
            let outcome = self.step();
            if done(self, &outcome) {
                return;
            }
            self.let_old_pools_drop();
        }
        panic!(
            "{what}: never; {:?} open, asked {:?}",
            self.step_now(),
            self.f.state.asked_pool_resize()
        );
    }

    /// Wait for the upload thread to drop what it was handed, with nothing
    /// being created there: the drop's own thread, never a sleep.
    fn let_old_pools_drop(&mut self) {
        let retiring = self
            .step_now()
            .is_some_and(|step| step.stage == ShPoolStepStage::Retiring);
        if retiring && !self.f.state.growth.is_creating() {
            let _ = self.f.state.growth.lane.settle();
        }
    }

    /// Frames until the planned resize asked for ends.
    pub(super) fn step_to_end(&mut self) -> ShPoolResizeEnd {
        let mut end = None;
        self.step_until("the resize ended", |level, _| {
            end = level.f.state.take_pool_resize_end();
            end.is_some()
        });
        end.unwrap()
    }

    /// Frames until `cluster` is sampled.
    pub(super) fn step_until_sampled(&mut self, cluster: u32) {
        self.step_until("the cluster is sampled", |level, _| {
            level.f.state.sampleable.contains(&cluster)
        });
    }

    pub(super) fn step_now(&self) -> Option<ShPoolStep> {
        self.f.state.pool_step()
    }

    pub(super) fn stands_in(&self, kind: ShPoolStepKind, stage: ShPoolStepStage) -> bool {
        self.step_now()
            .is_some_and(|step| (step.kind, step.stage) == (kind, stage))
    }

    pub(super) fn shape(&self) -> AtlasShape {
        self.f.state.gpu.as_ref().unwrap().shape
    }

    pub(super) fn sparse_capacity(&self, section_id: u32) -> (u32, u32) {
        let pools = self.f.state.gpu.as_ref().unwrap();
        (
            pools.sparse_entry_capacity(section_id),
            pools.sparse_tile_f16_capacity(section_id),
        )
    }

    /// Every generation event of the lane so far.
    pub(super) fn events(&self) -> Vec<GenerationEvent> {
        let ledger = self.f.state.growth.lane.ledger();
        ledger.lock().unwrap().events.to_vec()
    }

    /// Bytes of each generation created so far.
    pub(super) fn created(&self) -> Vec<u64> {
        self.events()
            .iter()
            .filter_map(|event| match event {
                GenerationEvent::Created { bytes, .. } => Some(*bytes),
                _ => None,
            })
            .collect()
    }

    /// The families the level streams, whole.
    pub(super) fn families(&self) -> Vec<(u32, (u32, u32))> {
        let map = self.f.state.pool_map.as_ref().unwrap();
        map.families
            .iter()
            .map(|family| (family.section_id, family.whole))
            .collect()
    }

    /// The bound a compiled window over `bricks` L0 bricks stores, whose pool
    /// is as many layers of [`brick_layers`]: the sizing's headroom fills the
    /// last one.
    pub(super) fn window(&self, bricks: u32) -> ShPoolBound {
        self.window_of(bricks * BRICK * 100 / 125, bricks)
    }

    /// A window of `dense_slots`, and `rows` of the level's equal sparse rows.
    pub(super) fn window_of(&self, dense_slots: u32, rows: u32) -> ShPoolBound {
        let count = self.f.map.row_count();
        ShPoolBound {
            dense_slots,
            sparse: self
                .families()
                .into_iter()
                .map(|(section_id, (entries, tiles))| {
                    (section_id, (entries / count * rows, tiles / count * rows))
                })
                .collect(),
        }
    }
}

/// Six one-brick clusters, every sparse family baked, over a layer each; the
/// last two resident, at the pool's far end.
pub(super) fn tail_resident(device: &GpuDevice, raw: &wgpu::Queue) -> Level {
    tail_resident_on(&FixtureGpu::new(device), raw)
}

/// [`tail_resident`], on passes compiled once for several levels.
pub(super) fn tail_resident_on(gpu: &FixtureGpu, raw: &wgpu::Queue) -> Level {
    let map = SyntheticMap::new([24, 4, 4], [1, 1, 1]).with_entries_per_row(3);
    let mut level = Level::on(gpu, raw, map, brick_layers(6), true);
    level.settle(&[0, 1, 2, 3, 4, 5], &[4, 5]);
    level
}

pub(super) fn node_ends(level: &Level) -> Vec<u32> {
    let slots = &level.f.state.node_slots;
    slots.iter().map(|(_, range)| range.end()).collect()
}
