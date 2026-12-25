// Work other threads hold that can still create a level's GPU resources, counted by level.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use postretro_memory::Lifetime;

/// What is queued or running off the frame thread for each level set, and can
/// still add to its bytes: each job sent to the upload thread, and each
/// staging pool, which a stream lane builds with. A release leaves both to
/// end by themselves, so the memory ledger alone cannot tell that a level has
/// left. The lock covers only the count, never the work.
#[derive(Debug, Default)]
pub(crate) struct LevelWork {
    /// Levels with work open, and how much: a handful at most.
    open: Mutex<Vec<(u64, usize)>>,
}

impl LevelWork {
    fn lock(&self) -> MutexGuard<'_, Vec<(u64, usize)>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Count one piece of `lifetime`'s work until the guard drops, on any
    /// thread. `None` for work that is no level set's.
    pub(crate) fn begin(self: &Arc<Self>, lifetime: Lifetime) -> Option<LevelWorkGuard> {
        let Lifetime::LevelSet(set) = lifetime else {
            return None;
        };
        let mut open = self.lock();
        match open.iter().position(|(of, _)| *of == set) {
            Some(at) => open[at].1 += 1,
            None => open.push((set, 1)),
        }
        drop(open);
        Some(LevelWorkGuard {
            work: Arc::clone(self),
            set,
        })
    }

    /// How much of `lifetime`'s work is open.
    pub(crate) fn open(&self, lifetime: Lifetime) -> usize {
        self.lock()
            .iter()
            .find(|(of, _)| Lifetime::LevelSet(*of) == lifetime)
            .map_or(0, |&(_, count)| count)
    }
}

/// One open piece of a level set's work. It drops after everything the work
/// made is on the ledger.
#[derive(Debug)]
pub(crate) struct LevelWorkGuard {
    work: Arc<LevelWork>,
    set: u64,
}

impl Drop for LevelWorkGuard {
    fn drop(&mut self) {
        let mut open = self.work.lock();
        if let Some(at) = open.iter().position(|(of, _)| *of == self.set) {
            open[at].1 -= 1;
            if open[at].1 == 0 {
                open.swap_remove(at);
            }
        }
    }
}
