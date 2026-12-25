//! One read lightmap pair's decode on the shared decode pool.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency)

use std::sync::Arc;
use std::sync::mpsc::SyncSender;
use std::time::{Duration, Instant};

use postretro_level_loader::PrlLoadError;

use super::route::{LightmapCompletion, LightmapReadResult, LightmapRouteLedger};
use super::source::LightmapBlockSource;
use crate::streaming::decode_pool::{DecodeJob, DecodeRank};
use crate::streaming::held_bytes::HeldBytes;
use crate::streaming::read_route::RouteKey;
use crate::streaming::request::{ReadRequest, StreamResource};
use crate::streaming::target_set::TargetSet;

/// A pair's stored bytes, charged to the route ledger at the pair's decoded
/// size from the moment it is queued until the frame consumes its
/// completion. A pair whose block left its targets is not decoded. The
/// charge moves on only with a decoded pair's completion; every other end
/// returns it.
pub(super) struct LightmapDecodeJob {
    pub(super) request: ReadRequest,
    pub(super) lightmap: Vec<u8>,
    pub(super) shadowmask: Option<Vec<u8>>,
    pub(super) held: HeldBytes,
    pub(super) source: Arc<dyn LightmapBlockSource>,
    /// The controller's block targets, checked before the decode; the
    /// block's membership and class there are the job's rank.
    pub(super) targets: Arc<TargetSet>,
    pub(super) ledger: Arc<LightmapRouteLedger>,
    /// Taken by the pair's one completion.
    pub(super) completed: Option<SyncSender<LightmapCompletion>>,
}

impl LightmapDecodeJob {
    /// Sends the pair's one completion. A gone session drops it, and its
    /// charge returns with it.
    fn complete(&mut self, result: LightmapReadResult, held: HeldBytes) {
        if let Some(completed) = self.completed.take() {
            let _ = completed.send(LightmapCompletion {
                request: self.request,
                result,
                held,
            });
        }
    }

    /// Returns the job's charge and completes its pair with `result`. The
    /// controller frees the pair's permit when it admits it; a gone session
    /// has nothing left to free.
    fn complete_uncharged(&mut self, result: LightmapReadResult) {
        self.held.release();
        self.complete(result, HeldBytes::default());
    }
}

impl DecodeJob for LightmapDecodeJob {
    /// Departed once the block leaves its targets (its run then completes
    /// cancelled without a decode), otherwise the block's live class.
    fn rank(&self) -> DecodeRank {
        DecodeRank::live(
            &self.targets,
            self.request.key,
            self.request.class,
            StreamResource::LightmapBlock,
        )
    }

    fn run(&mut self, route: &RouteKey, queue_wait: Duration) {
        if route.is_stopped() {
            return self.held.release();
        }
        let block = self.request.key;
        if !self.targets.contains(block) {
            // Left its targets while queued: no decode. A block targeted
            // again before this check decodes.
            return self.complete_uncharged(LightmapReadResult::Cancelled);
        }
        let started = Instant::now();
        let decoded = self.source.payload_from_pair_bytes(
            block,
            std::mem::take(&mut self.lightmap),
            self.shadowmask.take(),
        );
        self.ledger.record_decode(queue_wait, started.elapsed());
        if route.is_stopped() {
            return self.held.release();
        }
        match decoded {
            Ok(payload) => {
                let held = std::mem::take(&mut self.held);
                self.complete(LightmapReadResult::Decoded(payload), held);
            }
            Err(error) => self.complete_uncharged(LightmapReadResult::DecodeFailed(error)),
        }
    }

    fn discard(self: Box<Self>) {}

    /// The decode panicked before delivering: the pair fails like a corrupt
    /// one and is never uploaded. Never panics: the release is an atomic
    /// subtraction and a send to a gone session is ignored, so the pair
    /// completes unless its route stopped.
    fn panicked(mut self: Box<Self>, route: &RouteKey) {
        if route.is_stopped() {
            return;
        }
        let block = self.request.key;
        self.complete_uncharged(LightmapReadResult::DecodeFailed(
            PrlLoadError::SectionValidation {
                section: StreamResource::LightmapBlock.label(),
                message: format!("lightmap block {block} decode panicked"),
            },
        ));
    }
}
