// The reset spread's test fixtures: a rect mirror of the GPU, P52's direct check, and the spread driven beside the one-drain reference.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// The rect mirror holds each pool's written rects by origin, with the item
// each holds, moved by copies and overwritten by uploads, and the table the
// plans' writes leave. After each drain every resident entry must address a
// rect its own block wrote: the proof that no old entry addresses a rect a
// new pair took.

use std::collections::HashMap;
use std::sync::Arc;

use postretro_level_loader::LightmapTarget;

use crate::lightmap_pool::policy::gpu_mirror::GpuMirror;

use super::compaction_scale_tests::Rng;
use super::pool_test_fixtures::*;
use super::*;
pub(super) type Rect = (u32, u32, u32, u32, u32);

pub(super) fn rect(at: BlockPlacement, width: u32, height: u32) -> Rect {
    (at.layer, at.x, at.y, width, height)
}

pub(super) fn apart(a: Rect, b: Rect) -> bool {
    a.0 != b.0 || a.1 + a.3 <= b.1 || b.1 + b.3 <= a.1 || a.2 + a.4 <= b.2 || b.2 + b.4 <= a.2
}

/// A written rect's origin (layer, x, y) and what it holds (item, width,
/// height).
type Written = HashMap<(u32, u32, u32), (u32, u32, u32)>;

/// Each pool's written rects by origin, with the item each holds, and the
/// table: the GPU state the plans leave, at rect grain.
pub(super) struct RectMirror {
    written: PerPool<Written>,
    table: Vec<BlockTableEntry>,
}

impl RectMirror {
    /// The GPU as `model` left it: its table, and every entry's rects
    /// holding their own block.
    pub(super) fn of(model: &LightmapPoolModel) -> Self {
        let mut mirror = Self {
            written: PerPool::default(),
            table: (0..model.block_count())
                .map(|b| model.table_entry(b))
                .collect(),
        };
        for block in 0..model.block_count() {
            if let BlockTableEntry::Resident {
                addresses,
                width,
                height,
                mask_extents,
            } = model.table_entry(block)
            {
                mirror.write(
                    PoolKind::Lightmap,
                    rect(addresses.lightmap, width, height),
                    block,
                );
                if let MaskAddresses::Planes(planes) = addresses.masks {
                    for (plane, at) in planes.iter().enumerate() {
                        if let Some(at) = at {
                            let (w, h) = mask_extents[plane];
                            mirror.write(PoolKind::Mask, rect(*at, w, h), mask_item(block, plane));
                        }
                    }
                }
            }
        }
        mirror
    }

    fn write(&mut self, kind: PoolKind, at: Rect, item: u32) {
        self.written[kind].retain(|&(layer, x, y), &mut (w, h, _)| apart((layer, x, y, w, h), at));
        self.written[kind].insert((at.0, at.1, at.2), (at.3, at.4, item));
    }

    pub(super) fn execute(&mut self, plan: &DrainPlan) {
        for kind in PoolKind::ALL {
            for copy in &plan.pools[kind].copies {
                let src = rect(copy.src, copy.width, copy.height);
                let moved: Vec<_> = self.written[kind]
                    .iter()
                    .filter(|&(&(layer, x, y), &(w, h, _))| {
                        layer == src.0
                            && x >= src.1
                            && y >= src.2
                            && x + w <= src.1 + src.3
                            && y + h <= src.2 + src.4
                    })
                    .map(|(&(_, x, y), &(w, h, item))| (x - src.1, y - src.2, w, h, item))
                    .collect();
                self.written[kind].retain(|&(layer, x, y), &mut (w, h, _)| {
                    apart((layer, x, y, w, h), rect(copy.dst, copy.width, copy.height))
                });
                for (dx, dy, w, h, item) in moved {
                    let at = (copy.dst.layer, copy.dst.x + dx, copy.dst.y + dy);
                    self.written[kind].insert(at, (w, h, item));
                }
            }
        }
        for upload in &plan.uploads {
            let at = rect(upload.placement, upload.width, upload.height);
            self.write(PoolKind::Lightmap, at, upload.block);
            for (plane, place) in upload.planes.iter().enumerate() {
                if let Some(place) = place {
                    let (w, h) = upload.plane_extents[plane];
                    self.write(
                        PoolKind::Mask,
                        rect(*place, w, h),
                        mask_item(upload.block, plane),
                    );
                }
            }
        }
        for write in plan.writes() {
            self.table[write.index as usize - 1] = write.entry;
        }
    }

    fn holds(&self, kind: PoolKind, at: Rect, item: u32) -> bool {
        self.written[kind].get(&(at.0, at.1, at.2)) == Some(&(at.3, at.4, item))
    }

    /// The table equals the model's, and every resident entry addresses
    /// rects its own block wrote.
    pub(super) fn assert_matches(&self, model: &LightmapPoolModel) {
        for block in 0..model.block_count() {
            let entry = self.table[block as usize];
            assert_eq!(entry, model.table_entry(block), "entry of block {block}");
            let BlockTableEntry::Resident {
                addresses,
                width,
                height,
                mask_extents,
            } = entry
            else {
                continue;
            };
            let at = rect(addresses.lightmap, width, height);
            assert!(
                self.holds(PoolKind::Lightmap, at, block),
                "block {block}'s entry addresses {at:?}, which holds other texels"
            );
            if let MaskAddresses::Planes(planes) = addresses.masks {
                for (plane, place) in planes.iter().enumerate() {
                    let Some(place) = place else { continue };
                    let (w, h) = mask_extents[plane];
                    let item = mask_item(block, plane);
                    assert!(
                        self.holds(PoolKind::Mask, rect(*place, w, h), item),
                        "block {block} plane {plane} addresses other texels"
                    );
                }
            }
        }
    }
}

/// P52 stated directly: every entry a reset has yet to clear addresses no
/// rect a live block holds, and every live block's entry is its own.
pub(super) fn assert_old_entries_apart(model: &LightmapPoolModel) {
    let live: Vec<(PoolKind, Rect)> = PoolKind::ALL
        .iter()
        .flat_map(|&kind| {
            let pool = model.pool(kind);
            pool.resident.iter().map(move |&item| {
                let slot = pool.slot(item).unwrap();
                (kind, (slot.layer, slot.x, slot.y, slot.width, slot.height))
            })
        })
        .collect();
    for block in 0..model.block_count() {
        let entry = model.table_entry(block);
        if entry == model.live_entry(block) {
            continue;
        }
        assert!(
            !model.is_resident(block),
            "live block {block} samples an old entry"
        );
        let BlockTableEntry::Resident {
            addresses,
            width,
            height,
            mask_extents,
        } = entry
        else {
            panic!("block {block}'s old entry is not resident");
        };
        let mut old = vec![(PoolKind::Lightmap, rect(addresses.lightmap, width, height))];
        if let MaskAddresses::Planes(planes) = addresses.masks {
            for (plane, place) in planes.iter().enumerate() {
                if let Some(place) = place {
                    let (w, h) = mask_extents[plane];
                    old.push((PoolKind::Mask, rect(*place, w, h)));
                }
            }
        }
        for &(kind, at) in &old {
            for &(live_kind, taken) in &live {
                assert!(
                    kind != live_kind || apart(at, taken),
                    "block {block}'s old entry {at:?} addresses {taken:?}, which a new pair took"
                );
            }
        }
    }
}

/// A model under a history, with its mirrors.
pub(super) struct Side {
    pub(super) model: LightmapPoolModel,
    pub(super) rects: RectMirror,
    pub(super) texels: Option<GpuMirror>,
}

impl Side {
    pub(super) fn new(model: LightmapPoolModel, texels: bool) -> Self {
        let rects = RectMirror::of(&model);
        let texels = texels.then(|| GpuMirror::new(&model));
        Self {
            model,
            rects,
            texels,
        }
    }

    pub(super) fn drain(
        &mut self,
        reset: Option<&[LightmapTarget]>,
        set: &[LightmapTarget],
        remove: &[u32],
        ready: &[u32],
    ) -> &DrainPlan {
        let request = DrainRequest {
            target_reset: reset,
            target_set: set,
            target_remove: remove,
            ready,
            waiters: &[],
            cut: &[],
            bounds: DrainBounds::Play,
        };
        match reset {
            Some(_) => self.model.plan_drain_from_empty(request),
            None => self.model.plan_drain(request),
        };
        self.check();
        self.model.plan()
    }

    pub(super) fn check(&mut self) {
        let plan = self.model.plan();
        self.rects.execute(plan);
        self.rects.assert_matches(&self.model);
        if let Some(texels) = &mut self.texels {
            texels.execute(plan);
            texels.assert_matches(&self.model);
        }
        assert_old_entries_apart(&self.model);
    }

    /// Targeted blocks not resident, drawn by `pick`.
    pub(super) fn ready(&self, targets: &[Option<LightmapTarget>], pick: &[bool]) -> Vec<u32> {
        (0..targets.len() as u32)
            .filter(|&b| targets[b as usize].is_some() && pick[b as usize])
            .filter(|&b| !self.model.is_resident(b))
            .collect()
    }
}

pub(super) fn never_refused(model: &LightmapPoolModel) -> Vec<u32> {
    (0..model.block_count())
        .filter(|&b| model.target(b).is_some_and(|t| !t.is_band()) && model.is_resident(b))
        .collect()
}

/// The spread and the one-drain reference driven by one history: the same
/// target changes and resets, each its own ready pairs, as its controller
/// would send them.
pub(super) struct ResetPair {
    pub(super) spread: Side,
    pub(super) whole: Side,
    pub(super) targets: Vec<Option<LightmapTarget>>,
    pub(super) resets: usize,
    /// Resets that arrived while an earlier one's entries remained.
    pub(super) resets_mid_spread: usize,
    /// The spread's live pools and targets, held as a plan request holds
    /// them, so a reset swaps the standby in.
    lent: Option<(Arc<PerPool<PoolState>>, Arc<Targets>)>,
}

impl ResetPair {
    pub(super) fn new(
        model: impl Fn() -> LightmapPoolModel,
        texels: bool,
        entries_per_drain: usize,
    ) -> Self {
        let mut spread = model();
        spread.set_repack_copies_per_drain(usize::MAX);
        spread.set_reset_clears_ceiling(entries_per_drain);
        let mut whole = model();
        whole.set_repack_copies_per_drain(usize::MAX);
        whole.whole_reset = true;
        let blocks = spread.block_count() as usize;
        Self {
            spread: Side::new(spread, texels),
            whole: Side::new(whole, texels),
            targets: vec![None; blocks],
            resets: 0,
            resets_mid_spread: 0,
            lent: None,
        }
    }

    /// Hold the spread's live pools and targets, as a request taken now
    /// would, unless a request still holds the standby: the model asks for
    /// no chain then (`take_plan_request`).
    pub(super) fn lend(&mut self) {
        let model = &self.spread.model;
        if self.lent.is_none() && !model.standby_lent() {
            self.lent = Some((model.pools.lend(), model.targets.lend()));
        }
    }

    /// The request lets go.
    pub(super) fn let_go(&mut self) {
        self.lent = None;
    }

    /// The renderer lets go of a growth's old texture once the GPU is done
    /// with it.
    pub(super) fn release_retirement(&mut self) {
        for side in [&mut self.spread, &mut self.whole] {
            for kind in PoolKind::ALL {
                if side.model.retiring(kind) {
                    side.model.release_retirement(kind);
                }
            }
        }
    }

    pub(super) fn drain(&mut self, set: &[LightmapTarget], remove: &[u32], pick: &[bool]) {
        for t in set {
            self.targets[t.block as usize] = Some(*t);
        }
        for &b in remove {
            self.targets[b as usize] = None;
        }
        let ready = self.spread.ready(&self.targets, pick);
        let spreading = self.spread.model.reset_spreading();
        let plan = self.spread.drain(None, set, remove, &ready);
        if spreading {
            assert_eq!(
                spread_tests::copies(plan),
                0,
                "no copy while old entries remain"
            );
        }
        let ready = self.whole.ready(&self.targets, pick);
        self.whole.drain(None, set, remove, &ready);
        self.assert_invariants();
    }

    /// A new generation: the controller's whole target set as its reset.
    pub(super) fn reset(&mut self, targets: Vec<Option<LightmapTarget>>, pick: &[bool]) {
        self.resets += 1;
        self.resets_mid_spread += usize::from(self.spread.model.reset_spreading());
        self.targets = targets;
        let reset: Vec<LightmapTarget> = self.targets.iter().flatten().copied().collect();
        // A new controller holds nothing resident: every picked target's
        // pair is ready.
        let ready: Vec<u32> = reset
            .iter()
            .map(|t| t.block)
            .filter(|&b| pick[b as usize])
            .collect();
        let plan = self.spread.drain(Some(&reset), &[], &[], &ready);
        assert!(
            plan.evicted.is_empty(),
            "a reset reports nothing evicted: {:?}",
            plan.evicted
        );
        assert_eq!(
            spread_tests::copies(plan),
            0,
            "a reset drain copies nothing"
        );
        self.whole.drain(Some(&reset), &[], &[], &ready);
        self.assert_invariants();
    }

    pub(super) fn assert_invariants(&self) {
        for block in 0..self.targets.len() as u32 {
            assert_eq!(
                self.spread.model.target(block),
                self.whole.model.target(block)
            );
        }
        assert!(
            !self.whole.model.reset_spreading(),
            "the reference clears in its drain"
        );
    }

    /// Offer every targeted pair until both have nothing left to do, then
    /// compare: the same targets, the same never-refused residents, and no
    /// old entry left.
    pub(super) fn settle(&mut self) {
        let all = vec![true; self.targets.len()];
        let mut quiet = 0;
        for _ in 0..5000 {
            self.release_retirement();
            let before = (
                self.spread.model.resident_blocks().len(),
                self.whole.model.resident_blocks().len(),
            );
            self.drain(&[], &[], &all);
            let after = (
                self.spread.model.resident_blocks().len(),
                self.whole.model.resident_blocks().len(),
            );
            let busy = self.spread.model.reset_spreading()
                || self.spread.model.repack_spreading()
                || self.whole.model.repack_spreading()
                || before != after;
            quiet = if busy { 0 } else { quiet + 1 };
            if quiet == 3 {
                break;
            }
        }
        assert_eq!(quiet, 3, "the pair settled");
        self.let_go();
        assert_eq!(self.spread.model.reset_entries_left(), 0);
        assert_eq!(
            never_refused(&self.spread.model),
            never_refused(&self.whole.model),
            "the same mandatory and visible blocks resident"
        );
    }
}

/// The targets after a reset: each kept, dropped or retargeted at random,
/// and some new.
pub(super) fn redrawn(
    rng: &mut Rng,
    targets: &[Option<LightmapTarget>],
) -> Vec<Option<LightmapTarget>> {
    (0..targets.len() as u32)
        .map(|block| match (rng.below(6), targets[block as usize]) {
            (0, _) => None,
            (1, _) => Some(mandatory(block)),
            (2, _) => Some(band(block, rng.below(8) as u32)),
            (_, kept) => kept,
        })
        .collect()
}

pub(super) fn picks(rng: &mut Rng, blocks: usize) -> Vec<bool> {
    (0..blocks).map(|_| rng.below(2) == 0).collect()
}
