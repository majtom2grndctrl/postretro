//! Retired generations: each family's one displaced generation, held until
//! the submissions that read it complete.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use super::super::*;

impl StreamingGpuPools {
    /// Every retired generation whose submissions completed, taken out to
    /// drop: off the frame thread, through the growth lane, whose next
    /// creation waits behind the drop (`growth/lane.rs`).
    pub(in crate::render::sh_streaming) fn take_completed_retirement(
        &mut self,
    ) -> Vec<Box<dyn Send>> {
        fn done<T>(slot: &mut Option<T>, complete: impl Fn(&T) -> bool) -> Option<T> {
            slot.as_ref()
                .is_some_and(complete)
                .then(|| slot.take())
                .flatten()
        }
        let mut leftovers: Vec<Box<dyn Send>> = Vec::new();
        if let Some(retiring) = done(&mut self.retiring_dense, |retiring| {
            retiring.complete.load(Ordering::Acquire)
        }) {
            leftovers.push(Box::new(retiring));
        }
        if let Some(retiring) = done(&mut self.retiring_indirect, |retiring| {
            retiring.complete.load(Ordering::Acquire)
        }) {
            leftovers.push(Box::new(retiring));
        }
        for slot in [
            &mut self.retiring_direct_promotion,
            &mut self.retiring_direct_animated,
        ] {
            if let Some(retiring) = done(slot, |retiring| retiring.complete.load(Ordering::Acquire))
            {
                leftovers.push(Box::new(retiring));
            }
        }
        leftovers
    }

    /// Every retired generation and a spreading one, taken out whole. The
    /// session's end drops them off the frame thread with the lane; a restore
    /// drops them where it runs.
    pub(in crate::render::sh_streaming) fn take_every_generation_but_live(
        &mut self,
    ) -> Vec<Box<dyn Send>> {
        let mut leftovers: Vec<Box<dyn Send>> = Vec::new();
        if let Some(retiring) = self.retiring_dense.take() {
            leftovers.push(Box::new(retiring));
        }
        if let Some(retiring) = self.retiring_indirect.take() {
            leftovers.push(Box::new(retiring));
        }
        for slot in [
            &mut self.retiring_direct_promotion,
            &mut self.retiring_direct_animated,
        ] {
            if let Some(retiring) = slot.take() {
                leftovers.push(Box::new(retiring));
            }
        }
        if let Some(spread) = self.take_spread() {
            leftovers.push(Box::new(spread));
        }
        leftovers
    }

    pub(in crate::render::sh_streaming) fn retiring_capacity_bytes(&self) -> u64 {
        [
            self.retiring_dense
                .as_ref()
                .map(|retiring| retiring.capacity_bytes),
            self.retiring_indirect
                .as_ref()
                .map(|retiring| retiring.capacity_bytes),
            self.retiring_direct_promotion
                .as_ref()
                .map(|retiring| retiring.capacity_bytes),
            self.retiring_direct_animated
                .as_ref()
                .map(|retiring| retiring.capacity_bytes),
        ]
        .into_iter()
        .flatten()
        .try_fold(0u64, u64::checked_add)
        .expect("validated retired streamed pool capacities must not overflow")
    }
}
