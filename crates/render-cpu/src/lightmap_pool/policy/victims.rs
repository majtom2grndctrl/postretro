// The band victims a pair evicts, farthest lead first: an indexed heap kept as blocks land, leave and change class, so no rollback rebuilds it.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// The heap holds every resident band block of the lightmap pool, keyed by
// (lead, block), largest on top: the order a sort of the resident band blocks
// gives, popped from its far end. Each change costs a sift, so a rollback that
// undoes k frees and places costs k sifts and never a walk of the residents.

use super::gated::Gated;

/// Marks an item absent from the heap.
const ABSENT: u32 = u32::MAX;

/// One item's lead while its block is a band target, and its index into
/// the heap, [`ABSENT`] when out.
#[derive(Debug, Clone, Copy)]
struct Member {
    lead: Option<u32>,
    pos: u32,
}

const OUT: Member = Member {
    lead: None,
    pos: ABSENT,
};

#[derive(Debug, Clone)]
pub(super) struct BandVictims {
    members: Gated<Member>,
    heap: Vec<u32>,
}

// Heap operations this thread ran, for the proof that victim work follows the
// drain's own frees and places.
#[cfg(test)]
thread_local!(static VICTIM_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });

#[cfg(test)]
pub(super) fn victim_work() -> u64 {
    VICTIM_WORK.with(std::cell::Cell::get)
}

// Residents the rebuilt reference walked, for the same proof's baseline.
#[cfg(test)]
thread_local!(static REBUILT_WORK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) });

#[cfg(test)]
pub(super) fn rebuilt_work() -> u64 {
    REBUILT_WORK.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(super) fn count_rebuilt_work(units: usize) {
    REBUILT_WORK.with(|work| work.set(work.get() + units as u64));
}

#[cfg_attr(not(test), allow(unused_variables))]
pub(super) fn count_victim_work(units: usize) {
    #[cfg(test)]
    VICTIM_WORK.with(|work| work.set(work.get() + units as u64));
}

impl BandVictims {
    pub(super) fn new(items: usize) -> Self {
        Self {
            members: Gated::new(items, OUT),
            heap: Vec::new(),
        }
    }

    /// No lead and an empty heap, in constant work; the heap as it stood.
    pub(super) fn reset(&mut self, in_place: bool) -> Vec<u32> {
        self.members.reset(in_place);
        std::mem::take(&mut self.heap)
    }

    pub(super) fn undo_reset(&mut self, heap: Vec<u32>) {
        self.members.undo_reset();
        self.heap = heap;
    }

    pub(super) fn settle(&mut self) {
        self.members.settle();
    }

    fn lead(&self, item: u32) -> Option<u32> {
        self.members.get(item as usize).lead
    }

    fn pos(&self, item: u32) -> u32 {
        self.members.get(item as usize).pos
    }

    fn set_pos(&mut self, item: u32, pos: u32) {
        self.members
            .update(item as usize, |member| member.pos = pos);
    }

    /// The farthest-lead resident band block, highest id on a tie.
    pub(super) fn top(&self) -> Option<u32> {
        self.heap.first().copied()
    }

    /// `item`'s band lead, `None` when its block is no band target; and
    /// whether it is resident.
    pub(super) fn set_lead(&mut self, item: u32, lead: Option<u32>, resident: bool) {
        if self.pos(item) != ABSENT {
            self.remove(item);
        }
        self.members
            .update(item as usize, |member| member.lead = lead);
        self.sync(item, resident);
    }

    /// In while resident and band, out otherwise.
    pub(super) fn sync(&mut self, item: u32, resident: bool) {
        let member = resident && self.lead(item).is_some();
        match (self.pos(item) != ABSENT, member) {
            (false, true) => self.insert(item),
            (true, false) => self.remove(item),
            _ => {}
        }
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 2] {
        [self.members.capacity(), self.heap.capacity()]
    }

    fn key(&self, item: u32) -> (u32, u32) {
        (self.lead(item).unwrap_or(0), item)
    }

    fn insert(&mut self, item: u32) {
        count_victim_work(1);
        self.set_pos(item, self.heap.len() as u32);
        self.heap.push(item);
        self.sift_up(self.heap.len() - 1);
    }

    fn remove(&mut self, item: u32) {
        count_victim_work(1);
        let at = self.pos(item) as usize;
        let last = self.heap.len() - 1;
        self.swap(at, last);
        self.heap.pop();
        self.set_pos(item, ABSENT);
        if at < self.heap.len() {
            self.sift_up(at);
            self.sift_down(at);
        }
    }

    fn swap(&mut self, a: usize, b: usize) {
        self.heap.swap(a, b);
        self.set_pos(self.heap[a], a as u32);
        self.set_pos(self.heap[b], b as u32);
    }

    fn sift_up(&mut self, mut at: usize) {
        while at > 0 {
            let parent = (at - 1) / 2;
            if self.key(self.heap[at]) <= self.key(self.heap[parent]) {
                break;
            }
            self.swap(at, parent);
            at = parent;
        }
    }

    fn sift_down(&mut self, mut at: usize) {
        loop {
            let mut largest = at;
            for child in [2 * at + 1, 2 * at + 2] {
                if child < self.heap.len()
                    && self.key(self.heap[child]) > self.key(self.heap[largest])
                {
                    largest = child;
                }
            }
            if largest == at {
                break;
            }
            self.swap(at, largest);
            at = largest;
        }
    }
}
