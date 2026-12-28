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
        if let Ok(pool) = pool.get_or_build() {
            let group = pool.group();
            let freed = group.spawn(Priority::Load, move |_| drop(level));
            self.0 = Step::Freeing {
                _group: group,
                freed,
            };
        }
    }

    pub(super) fn try_finish(&mut self) -> bool {
        match &mut self.0 {
            Step::Drawn(_) => false,
            Step::Freeing { freed, .. } => freed.try_take().is_some(),
            Step::Gone => true,
        }
    }
}
