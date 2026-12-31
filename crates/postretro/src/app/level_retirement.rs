// What a level leaves behind on a swap: memory alone, freed on the load pool a
// frame or two after the players left it.
// See: context/lib/boot_sequence.md §3 (Freeing the level left behind)

use postretro_level_loader::LevelWorld;
use postretro_memory::HostRow;
use postretro_renderer::RetiredLevelSet;

use crate::collision::CollisionWorld;
use crate::collision::moving::MoverCollider;
use crate::load_pool::{EngineLoadPool, Priority, TaskGroup, TaskHandle};
use crate::nav::NavGraph;

/// What a released level only held. Nothing reads it: dropping it is all that is
/// left to do, on any thread.
#[allow(dead_code)]
#[derive(Default)]
pub(crate) struct RetiredLevel {
    pub(crate) set: Option<RetiredLevelSet>,
    pub(crate) world: Option<LevelWorld>,
    /// The world's bytes in the memory report. Dropped after it.
    pub(crate) world_row: Option<HostRow>,
    pub(crate) collision: CollisionWorld,
    pub(crate) mover_colliders: Vec<MoverCollider>,
    pub(crate) navigation: Option<NavGraph>,
}

impl RetiredLevel {
    /// No frame the GPU still draws holds any of it.
    fn is_drawn_out(&self) -> bool {
        self.set.as_ref().is_none_or(RetiredLevelSet::is_drawn_out)
    }
}

/// A retired level on its way out. Its set waits for the GPU first: until then
/// the frames that drew it hold its resources too, and the thread that submits
/// next would free them.
pub(crate) struct LevelRetirement(Step);

enum Step {
    Drawn(Box<RetiredLevel>),
    /// The group keeps the task: dropping it would drop a queued one here.
    Freeing {
        _group: TaskGroup,
        freed: TaskHandle<()>,
    },
    Gone,
}

impl std::fmt::Debug for LevelRetirement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            Step::Drawn(_) => "Drawn",
            Step::Freeing { .. } => "Freeing",
            Step::Gone => "Gone",
        })
    }
}

impl LevelRetirement {
    pub(super) fn new(level: RetiredLevel) -> Self {
        Self(Step::Drawn(Box::new(level)))
    }

    /// Hand the level to `pool` once the GPU is done with it, or whatever it
    /// still draws with `device_gone`. A pool that cannot start frees it here.
    ///
    /// It goes ahead of a load's queued tasks: until it is freed its bytes stay
    /// counted, and no streamed pool may change size beside another load.
    pub(super) fn free_on(&mut self, pool: &mut EngineLoadPool, device_gone: bool) {
        let Step::Drawn(level) = &self.0 else {
            return;
        };
        if !device_gone && !level.is_drawn_out() {
            return;
        }
        let Step::Drawn(level) = std::mem::replace(&mut self.0, Step::Gone) else {
            return;
        };
        let pool = match pool.get_or_build() {
            Ok(pool) => pool,
            Err(error) => {
                log::warn!(
                    "[Loader] freeing the level left behind on the frame thread: the engine load pool could not start: {error}"
                );
                return;
            }
        };
        let group = pool.group();
        let freed = group.spawn(Priority::Ui, move |_| {
            #[cfg(feature = "dev-tools")]
            let set = level.set.as_ref();
            #[cfg(feature = "dev-tools")]
            let _told = set.and_then(RetiredLevelSet::mark_freeing);
            drop(level);
        });
        self.0 = Step::Freeing {
            _group: group,
            freed,
        };
    }

    /// Whether it still has the level's GPU set to free. Test-only.
    #[cfg(test)]
    pub(super) fn holds_a_set(&self) -> bool {
        matches!(&self.0, Step::Drawn(level) if level.set.is_some())
    }

    pub(super) fn try_finish(&mut self) -> bool {
        match &mut self.0 {
            Step::Drawn(_) => false,
            Step::Freeing { freed, .. } => freed.try_take().is_some(),
            Step::Gone => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    // Regression: a level left behind was freed only once every task the next
    // load had queued was done.
    #[test]
    fn a_retired_level_is_freed_ahead_of_a_loads_queued_tasks() {
        let mut pool = EngineLoadPool::with_width(1);
        let tasks = pool.get_or_build().unwrap().group();
        // Each task says it started, then holds the one worker until let go.
        let hold = |priority| {
            let (started, has_started) = mpsc::channel();
            let (release, released) = mpsc::channel::<()>();
            let task = tasks.spawn(priority, move |_| {
                started.send(()).unwrap();
                let _ = released.recv();
            });
            (task, has_started, release)
        };
        let (_running, has_started, release_running) = hold(Priority::Load);
        has_started.recv().unwrap();
        let (_queued, load_goes_on, _release_queued) = hold(Priority::Load);

        let mut retired = LevelRetirement::new(RetiredLevel::default());
        retired.free_on(&mut pool, false);
        assert!(!retired.try_finish(), "the worker is busy");
        drop(release_running);
        load_goes_on.recv().unwrap();
        assert!(retired.try_finish());
    }
}
