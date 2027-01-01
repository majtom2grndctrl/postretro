//! What a commit stage does on one call: all of it, or one unit. A unit is one
//! entity's share of a pass, so a run can stop between any two.
//! See: context/lib/boot_sequence.md §3

use postretro_entities::EntityId;

/// Whether a stage has more units to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StageProgress {
    More,
    Done,
}

/// A stage's pass over entities already in the registry, one a unit. The list
/// is taken as the pass starts, so an entity may be gone by its turn. One pass
/// at a time: the stage that starts it runs it out.
#[derive(Default)]
pub(super) struct EntityPass {
    left: Option<std::vec::IntoIter<EntityId>>,
}

impl EntityPass {
    /// The next entity of the pass `list` starts, and whether another follows.
    /// A pass over nothing takes one call.
    pub(super) fn next(
        &mut self,
        list: impl FnOnce() -> Vec<EntityId>,
    ) -> (Option<EntityId>, StageProgress) {
        let left = self.left.get_or_insert_with(|| list().into_iter());
        let id = left.next();
        if !left.as_slice().is_empty() {
            return (id, StageProgress::More);
        }
        self.left = None;
        (id, StageProgress::Done)
    }
}
