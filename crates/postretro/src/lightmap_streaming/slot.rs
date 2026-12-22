//! A block's controller state between demand and the renderer's pool.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use super::*;

/// Where a block is between demand and the renderer's pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockPhase {
    Absent,
    /// Submitted to the issuer; one completion will arrive.
    InFlight,
    /// Both halves read, waiting for the shared drain budget.
    Ready,
    /// Handed to the renderer in the outstanding batch.
    InDrain,
    /// Given room, its batch still out on the renderer's stream thread: a
    /// miss whose permit went back as it was placed, and whose in-hand bytes
    /// stay charged until the batch lands.
    Placed,
    /// Its batch landed; sampleable until evicted.
    Installed,
    /// A band pair the renderer had no room for. Not requested again
    /// until each pool that refused it reports room for one more of its slots
    /// than it had at refusal.
    Refused,
    /// The read, the decode, or the renderer's install failed. Not
    /// retried until the block leaves demand and returns, and then only once.
    Failed,
}

impl BlockPhase {
    /// Whether the pair is resident or on its way: read, being read, or in
    /// the renderer's hands. Only then is a held block raised to at least
    /// visible.
    pub(super) fn holds_pair(self) -> bool {
        matches!(
            self,
            Self::InFlight | Self::Ready | Self::InDrain | Self::Placed | Self::Installed
        )
    }
}

/// The halves of a block the renderer holds pool room for: reported band
/// headroom already leaves them out, so a pair in hand is not charged for them
/// again. A block can hold room in one pool only, or for one plane of two.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct HeldRoom {
    lightmap: bool,
    planes: [bool; 2],
}

impl HeldRoom {
    /// Records one pool item's room, and whether that changed anything.
    pub(super) fn set(&mut self, kind: PoolKind, item: u32, held: bool) -> bool {
        let half = match kind {
            PoolKind::Lightmap => &mut self.lightmap,
            PoolKind::Mask => &mut self.planes[mask_item_plane(item)],
        };
        std::mem::replace(half, held) != held
    }

    /// What a pair in hand still takes from each pool's headroom: its slots
    /// with no room held.
    pub(super) fn unheld_texels(self, facts: &BlockFacts) -> PerPool<u64> {
        let held_mask: u64 = (0..2)
            .filter(|&plane| self.planes[plane])
            .map(|plane| facts.mask_plane_texels[plane])
            .sum();
        PerPool {
            lightmap: if self.lightmap {
                0
            } else {
                facts.texels.lightmap
            },
            mask: facts.texels.mask - held_mask,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct BlockSlot {
    pub(super) phase: BlockPhase,
    pub(super) target: Option<BlockTarget>,
    /// The target the renderer last accepted.
    pub(super) sent: Option<LightmapTarget>,
    /// Queued in `pending_delta`.
    pub(super) pending_delta: bool,
    /// Ready, handed back by a held outcome: never offered again, it rides
    /// the first batch after the hold uncharged, as one of its waiters.
    pub(super) waiting: bool,
    /// Ready, owned back by an outcome that cut it for the renderer's frame
    /// budget: `counters.drains` at its first cut. Never offered again, it
    /// rides a later batch uncharged, ahead of new pairs. Never with
    /// `waiting`: a held outcome makes it a waiter.
    pub(super) cut_since: Option<u64>,
    /// Its wait passed the ceiling and was logged.
    pub(super) cut_wait_logged: bool,
    /// What the pair is charged against while it is in hand.
    pub(super) charge: PairCharge,
    pub(super) room_held: HeldRoom,
    /// The in-flight read was requested optional and its block has not been
    /// promoted since: a promotion clears it and counts one in-flight lift.
    pub(super) optional_in_flight: bool,
    /// Failures this generation; the first warns.
    pub(super) failures: u8,
    /// Each pool's band headroom when the pair was refused.
    pub(super) refused_headroom: PerPool<u64>,
    /// The pools that refused it: only their room can bring it back.
    pub(super) refused_by: PerPool<bool>,
    /// This frame's drain and outcome verdicts, for its miss cause.
    pub(super) marks: FrameMarks,
}

impl BlockSlot {
    /// Whether a pair in hand is still charged for its pool room: from its
    /// placement on, the pool's reported headroom leaves that room out.
    pub(super) fn charges_room(&self) -> bool {
        self.phase != BlockPhase::Placed
    }

    /// Whether a pair in hand still holds its permit: until its placement.
    pub(super) fn holds_permit(&self) -> bool {
        self.phase != BlockPhase::Placed
    }
}
