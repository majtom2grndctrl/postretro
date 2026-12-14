// The band victims a pair evicts, farthest lead first: an indexed heap kept as blocks land, leave and change class, so no rollback rebuilds it.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// The heap holds every resident band block of the lightmap pool, keyed by
// (lead, block), largest on top: the order a sort of the resident band blocks
// gives, popped from its far end. Each change costs a sift, so a rollback that
// undoes k frees and places costs k sifts and never a walk of the residents.

/// Marks an item absent from the heap.
const ABSENT: u32 = u32::MAX;

#[derive(Debug, Clone)]
pub(super) struct BandVictims {
    /// The item's lead while its block is a band target.
    lead: Vec<Option<u32>>,
    heap: Vec<u32>,
    /// Index into `heap`, [`ABSENT`] when out.
    pos: Vec<u32>,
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
            lead: vec![None; items],
            heap: Vec::new(),
            pos: vec![ABSENT; items],
        }
    }

    /// Nothing resident: the leads stand.
    pub(super) fn emptied(&self) -> Self {
        Self {
            lead: self.lead.clone(),
            heap: Vec::new(),
            pos: vec![ABSENT; self.pos.len()],
        }
    }

    /// The farthest-lead resident band block, highest id on a tie.
    pub(super) fn top(&self) -> Option<u32> {
        self.heap.first().copied()
    }

    /// `item`'s band lead, `None` when its block is no band target; and
    /// whether it is resident.
    pub(super) fn set_lead(&mut self, item: u32, lead: Option<u32>, resident: bool) {
        if self.pos[item as usize] != ABSENT {
            self.remove(item);
        }
        self.lead[item as usize] = lead;
        self.sync(item, resident);
    }

    /// In while resident and band, out otherwise.
    pub(super) fn sync(&mut self, item: u32, resident: bool) {
        let member = resident && self.lead[item as usize].is_some();
        match (self.pos[item as usize] != ABSENT, member) {
            (false, true) => self.insert(item),
            (true, false) => self.remove(item),
            _ => {}
        }
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 3] {
        [
            self.lead.capacity(),
            self.heap.capacity(),
            self.pos.capacity(),
        ]
    }

    fn key(&self, item: u32) -> (u32, u32) {
        (self.lead[item as usize].unwrap_or(0), item)
    }

    fn insert(&mut self, item: u32) {
        count_victim_work(1);
        self.pos[item as usize] = self.heap.len() as u32;
        self.heap.push(item);
        self.sift_up(self.heap.len() - 1);
    }

    fn remove(&mut self, item: u32) {
        count_victim_work(1);
        let at = self.pos[item as usize] as usize;
        let last = self.heap.len() - 1;
        self.swap(at, last);
        self.heap.pop();
        self.pos[item as usize] = ABSENT;
        if at < self.heap.len() {
            self.sift_up(at);
            self.sift_down(at);
        }
    }

    fn swap(&mut self, a: usize, b: usize) {
        self.heap.swap(a, b);
        self.pos[self.heap[a] as usize] = a as u32;
        self.pos[self.heap[b] as usize] = b as u32;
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
