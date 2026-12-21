//! Target slices' test fixture: a level whose camera cells retarget in
//! slices, and the controller beside the renderer's pool model.
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool: Hold, Reset)

use std::ops::Range;

use postretro_level_loader::{LightmapBlockClass, LightmapDrainBatch};
use postretro_render_cpu::lightmap_pool::LightmapPoolModel;

use super::*;
use crate::lightmap_streaming::source::LightmapBlockSource;
use crate::lightmap_streaming::test_fixtures::*;

use LightmapBlockClass::{Band, Mandatory, Visible};

/// Blocks in the level: one per cell, cell c owning block c.
pub(super) const BLOCKS: u32 = 2048;
/// Camera cells, each baking its own sets below.
pub(super) const A: u32 = 0;
pub(super) const B: u32 = 600;
pub(super) const C: u32 = 1;
pub(super) const D: u32 = 2;
/// D with block 621 out of its band.
pub(super) const D_LESS: u32 = 3;
/// Baked leads, metres: within L (16 m), and in the band past it.
pub(super) const NEAR: u32 = 0;
pub(super) const FAR_LEAD: u32 = 20;

/// One camera cell's baked rows: block ranges and their lead.
pub(super) type CameraRows = (u32, Vec<(Range<u32>, u32)>);

/// Every camera's baked rows.
pub(super) fn cameras() -> Vec<CameraRows> {
    vec![
        (A, vec![(0..300, NEAR), (300..600, FAR_LEAD)]),
        (B, vec![(600..900, NEAR), (900..1200, FAR_LEAD)]),
        (
            C,
            vec![
                (0..50, NEAR),
                (270..300, NEAR),
                (1000..1050, NEAR),
                (300..600, FAR_LEAD),
                (2000..2010, FAR_LEAD),
            ],
        ),
        (D, vec![(1300..1600, NEAR), (600..622, FAR_LEAD)]),
        (D_LESS, vec![(1300..1600, NEAR), (600..621, FAR_LEAD)]),
    ]
}

/// The level above, before any frame.
pub(super) fn level() -> Rig {
    let rows: Vec<(u32, u32, u32)> = cameras()
        .into_iter()
        .flat_map(|(camera, ranges)| {
            ranges
                .into_iter()
                .flat_map(move |(cells, lead)| cells.map(move |cell| (camera, cell, lead)))
        })
        .collect();
    let blocks = (0..BLOCKS)
        .map(|block| BlockSpec::standard(block, block, 64, true))
        .collect();
    Rig::new(blocks, residency_set(BLOCKS, &rows, 32), None)
}

/// A unit's slice key: removes 0, then sets 1 + class.
pub(super) type Unit = (u8, u32);

pub(super) fn removes(blocks: impl IntoIterator<Item = u32>) -> Vec<Unit> {
    blocks.into_iter().map(|block| (0, block)).collect()
}

pub(super) fn sets(class: LightmapBlockClass, blocks: impl IntoIterator<Item = u32>) -> Vec<Unit> {
    blocks
        .into_iter()
        .map(|block| (1 + class as u8, block))
        .collect()
}

/// A batch's units in slice order. The wire lists sort by block id; the
/// order across a batch's units is removes, then sets by class.
pub(super) fn units(batch: &LightmapDrainBatch) -> Vec<Unit> {
    let mut units = removes(batch.target_remove.iter().copied());
    let mut set: Vec<Unit> = batch
        .target_set
        .iter()
        .chain(batch.target_reset.iter().flatten())
        .map(|target| (1 + target.class as u8, target.block))
        .collect();
    set.sort_unstable();
    units.extend(set);
    units
}

pub(super) fn ready_blocks(batch: &LightmapDrainBatch) -> Vec<u32> {
    let mut blocks: Vec<u32> = batch.ready.iter().map(|pair| pair.block).collect();
    blocks.sort_unstable();
    blocks
}

/// The controller's in-hand bytes are its pairs' in hand, each once: none
/// released twice or kept after its release.
pub(super) fn assert_in_hand_agrees(rig: &Rig, when: &str) {
    let controller = &rig.controller;
    let bytes: u64 = (0..BLOCKS)
        .filter(|&block| {
            matches!(
                controller.phase(block),
                BlockPhase::InFlight | BlockPhase::Ready | BlockPhase::InDrain | BlockPhase::Placed
            )
        })
        .map(|block| controller.map.facts(block).pair_bytes())
        .sum();
    assert_eq!(controller.in_hand_bytes, bytes, "{when}");
}

pub(super) fn nothing_outstanding(rig: &Rig) -> bool {
    rig.controller.pending_delta.is_empty() && rig.controller.reset.unsent() == 0
}

/// The controller beside the renderer's pool model: every batch the model
/// plans, its outcome applied, and the model's targets checked against what
/// the controller counts sent after every outcome and every rollback.
pub(super) struct Slices {
    pub(super) rig: Rig,
    pub(super) model: LightmapPoolModel,
    pub(super) generation: u64,
    /// A cost a target unit the renderer reports in place of the fixture's
    /// priced clock, in nanoseconds; `None` keeps the slower target's.
    pub(super) unit_ns: Option<u64>,
}

impl Slices {
    pub(super) fn new() -> Self {
        let rig = level();
        let model = pool_model(&rig.source);
        Self {
            rig,
            model,
            generation: 0,
            unit_ns: None,
        }
    }

    /// Camera A settled: its targets sent whole while settling, its reads
    /// dropped so the camera's next reads are the test's.
    pub(super) fn settled_at_a() -> Self {
        Self::settled_at_a_costing(None)
    }

    /// [`Self::settled_at_a`] with the renderer reporting `unit_ns` a
    /// target unit applied from the entry's reset on.
    pub(super) fn settled_at_a_costing(unit_ns: Option<u64>) -> Self {
        let mut slices = Self::new();
        slices.unit_ns = unit_ns;
        let batch = slices.rig.settling_portal(A, &[]).unwrap();
        assert_eq!(units(&batch).len(), 600, "the entry's reset goes whole");
        slices.land(batch);
        slices.rig.controller.cancel_in_flight();
        slices.rig.requests.clear();
        slices
    }

    pub(super) fn land(&mut self, batch: LightmapDrainBatch) {
        batch
            .validate_contract(BLOCKS, self.rig.source.content_tag())
            .unwrap();
        let mut outcome = renderer_drain(&mut self.model, batch, &mut self.generation);
        if let Some(ns) = self.unit_ns {
            outcome.target_apply_ns = outcome.target_units_applied as u64 * ns;
        }
        assert!(outcome.refused.is_empty(), "{:?}", outcome.refused);
        self.rig.controller.apply_outcome(outcome).unwrap();
        self.assert_applied_equals_sent("after an outcome");
    }

    /// The target units the next play slice carries.
    pub(super) fn size(&self) -> usize {
        self.rig.controller.play_slice_size()
    }

    /// One play frame: its batch's units, after the model applied them. The
    /// batch carries no more than the slice size in force when it was built.
    pub(super) fn frame(&mut self, camera: u32, drawn: &[u32]) -> (Vec<Unit>, Vec<u32>) {
        let size = self.size();
        let batch = self
            .rig
            .portal(camera, drawn)
            .expect("no outcome outstanding");
        let (units, ready) = (units(&batch), ready_blocks(&batch));
        assert!(
            units.len() <= size,
            "a slice of {} past {size}",
            units.len()
        );
        self.land(batch);
        (units, ready)
    }

    /// Play frames at `camera` until nothing is outstanding: each batch's
    /// units.
    pub(super) fn frames_until_sent(&mut self, camera: u32, drawn: &[u32]) -> Vec<Vec<Unit>> {
        let mut batches = Vec::new();
        while batches.is_empty() || !nothing_outstanding(&self.rig) {
            assert!(batches.len() < 16, "the slices never end");
            batches.push(self.frame(camera, drawn).0);
        }
        batches
    }

    pub(super) fn assert_applied_equals_sent(&self, when: &str) {
        for block in 0..BLOCKS {
            assert_eq!(
                self.model.applied_target(block),
                self.rig.controller.slots[block as usize].sent,
                "{when}: block {block}"
            );
        }
    }
}

/// The teleport from A to B with 380..390 drawn: A's targets B does not hold
/// leave, B's mandatory and band targets arrive, and the drawn blocks turn
/// visible.
pub(super) fn teleport_units() -> Vec<Unit> {
    let mut units = removes((0..380).chain(390..600));
    units.extend(sets(Mandatory, 600..900));
    units.extend(sets(Visible, 380..390));
    units.extend(sets(Band, 900..1200));
    units
}

pub(super) fn drawn_at_b() -> Vec<u32> {
    (380..390).collect()
}
