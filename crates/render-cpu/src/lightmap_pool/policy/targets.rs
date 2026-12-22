// Every block's target, and the targeted blocks as a list, so a reset walks the targets it holds and never every block.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use super::Target;
use super::gated::Gated;

/// Marks a block absent from the list.
const ABSENT: u32 = u32::MAX;

/// A block's target, and its index into the list, [`ABSENT`] when
/// untargeted.
#[derive(Debug, Clone, Copy)]
struct Entry {
    target: Option<Target>,
    pos: u32,
}

const UNTARGETED: Entry = Entry {
    target: None,
    pos: ABSENT,
};

#[derive(Debug, Clone)]
pub(super) struct Targets {
    by_block: Gated<Entry>,
    /// Targeted blocks, in no particular order.
    list: Vec<u32>,
}

impl Targets {
    pub(super) fn new(blocks: usize) -> Self {
        Self {
            by_block: Gated::new(blocks, UNTARGETED),
            list: Vec::new(),
        }
    }

    pub(super) fn get(&self, block: u32) -> Option<Target> {
        self.by_block.get(block as usize).target
    }

    pub(super) fn set(&mut self, block: u32, target: Option<Target>) {
        let at = block as usize;
        let entry = self.by_block.get(at);
        let pos = match (entry.target.is_some(), target.is_some()) {
            (false, true) => {
                self.list.push(block);
                self.list.len() as u32 - 1
            }
            (true, false) => {
                let pos = entry.pos as usize;
                self.list.swap_remove(pos);
                if let Some(&moved) = self.list.get(pos) {
                    self.by_block
                        .update(moved as usize, |entry| entry.pos = pos as u32);
                }
                ABSENT
            }
            _ => entry.pos,
        };
        self.by_block.set(at, Entry { target, pos });
    }

    /// Targeted blocks, in no particular order.
    pub(super) fn targeted(&self) -> &[u32] {
        &self.list
    }

    /// No block targeted, in constant work; the list as it stood.
    pub(super) fn reset(&mut self, in_place: bool) -> Vec<u32> {
        self.by_block.reset(in_place);
        std::mem::take(&mut self.list)
    }

    pub(super) fn undo_reset(&mut self, list: Vec<u32>) {
        self.by_block.undo_reset();
        self.list = list;
    }

    pub(super) fn settle(&mut self) {
        self.by_block.settle();
    }

    /// Every block's target, for a test's comparison.
    #[cfg(test)]
    pub(super) fn to_vec(&self) -> Vec<Option<Target>> {
        (0..self.by_block.len() as u32)
            .map(|block| self.get(block))
            .collect()
    }
}
