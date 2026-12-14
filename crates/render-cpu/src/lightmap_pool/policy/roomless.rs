// One pool's mandatory and visible items with neither a place nor held room, kept as state changes, so room is held per changed target and a bounded retry.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// An item joins when it becomes mandatory or visible, loses its place, or
// gives up its room while still wanted, and leaves when any of those undo. It
// joins untried; a try that finds no room moves it to the back of the tried
// queue, stamped with the pool's free count. The shelf allocator is monotone:
// with nothing freed, no layer added and no allocator swapped in, a shape that
// found no room finds none after more allocations either. So a tried item is
// worth trying again only once the free count passes its stamp, and the queue,
// stamped in order, holds those items at its front.

/// Ends a list, and marks an item linked into none.
const NIL: u32 = u32::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Queue {
    Out,
    Untried,
    Tried,
}

#[derive(Debug, Clone, Copy)]
struct Ends {
    head: u32,
    tail: u32,
}

const EMPTY: Ends = Ends {
    head: NIL,
    tail: NIL,
};

#[derive(Debug, Clone)]
pub(super) struct Roomless {
    /// The item's block is a mandatory or visible target.
    wanted: Vec<bool>,
    queue: Vec<Queue>,
    prev: Vec<u32>,
    next: Vec<u32>,
    /// The free count when the item's last try found no room.
    tried_at: Vec<u64>,
    untried: Ends,
    tried: Ends,
    /// Bumped whenever the pool may hold more free room than before: a free,
    /// a growth, or an allocator swapped in.
    freed: u64,
}

impl Roomless {
    pub(super) fn new(items: usize) -> Self {
        Self {
            wanted: vec![false; items],
            queue: vec![Queue::Out; items],
            prev: vec![NIL; items],
            next: vec![NIL; items],
            tried_at: vec![0; items],
            untried: EMPTY,
            tried: EMPTY,
            freed: 0,
        }
    }

    /// Nothing placed and no room held: every wanted item untried, in item
    /// order. Walks every item, as the reset that empties the pool does.
    pub(super) fn emptied(&self, items: &[u32]) -> Self {
        let mut emptied = Self::new(self.wanted.len());
        emptied.wanted.clone_from(&self.wanted);
        for &item in items {
            if emptied.wanted[item as usize] {
                emptied.push_back(Queue::Untried, item);
            }
        }
        emptied
    }

    pub(super) fn is_wanted(&self, item: u32) -> bool {
        self.wanted[item as usize]
    }

    pub(super) fn set_wanted(&mut self, item: u32, wanted: bool) {
        self.wanted[item as usize] = wanted;
    }

    pub(super) fn note_freed(&mut self) {
        self.freed += 1;
    }

    /// Link `item` in when it has just become roomless, out when it no
    /// longer is. Constant work.
    pub(super) fn sync(&mut self, item: u32, member: bool) {
        match (self.queue[item as usize], member) {
            (Queue::Out, true) => self.push_back(Queue::Untried, item),
            (Queue::Untried | Queue::Tried, false) => self.unlink(item),
            _ => {}
        }
    }

    /// Unlink every untried item and up to `retries` tried ones that a free
    /// since their try may seat, into `out`. Work: what it returns.
    pub(super) fn take_candidates(&mut self, out: &mut Vec<u32>, retries: usize) {
        while self.untried.head != NIL {
            let item = self.untried.head;
            self.unlink(item);
            out.push(item);
        }
        let mut taken = 0;
        while taken < retries
            && self.tried.head != NIL
            && self.tried_at[self.tried.head as usize] < self.freed
        {
            let item = self.tried.head;
            self.unlink(item);
            out.push(item);
            taken += 1;
        }
    }

    /// `item`, taken as a candidate, found no room: it waits for a free.
    pub(super) fn mark_tried(&mut self, item: u32) {
        debug_assert_eq!(
            self.queue[item as usize],
            Queue::Out,
            "a candidate is unlinked"
        );
        self.tried_at[item as usize] = self.freed;
        self.push_back(Queue::Tried, item);
    }

    /// Tried items a free since their try makes worth trying again.
    #[cfg(test)]
    pub(super) fn retries_due(&self) -> usize {
        let mut due = 0;
        let mut at = self.tried.head;
        while at != NIL && self.tried_at[at as usize] < self.freed {
            due += 1;
            at = self.next[at as usize];
        }
        due
    }

    /// Every linked item, ascending: the roomless set itself.
    #[cfg(test)]
    pub(super) fn members(&self) -> Vec<u32> {
        let mut members: Vec<u32> = (0..self.queue.len() as u32)
            .filter(|&item| self.queue[item as usize] != Queue::Out)
            .collect();
        members.sort_unstable();
        members
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 5] {
        [
            self.wanted.capacity(),
            self.queue.capacity(),
            self.prev.capacity(),
            self.next.capacity(),
            self.tried_at.capacity(),
        ]
    }

    fn ends(&mut self, queue: Queue) -> &mut Ends {
        match queue {
            Queue::Untried => &mut self.untried,
            Queue::Tried => &mut self.tried,
            Queue::Out => unreachable!("an unlinked item has no list"),
        }
    }

    fn push_back(&mut self, queue: Queue, item: u32) {
        let tail = self.ends(queue).tail;
        self.queue[item as usize] = queue;
        self.prev[item as usize] = tail;
        self.next[item as usize] = NIL;
        match tail {
            NIL => self.ends(queue).head = item,
            tail => self.next[tail as usize] = item,
        }
        self.ends(queue).tail = item;
    }

    fn unlink(&mut self, item: u32) {
        let at = item as usize;
        let queue = self.queue[at];
        let (prev, next) = (self.prev[at], self.next[at]);
        match prev {
            NIL => self.ends(queue).head = next,
            prev => self.next[prev as usize] = next,
        }
        match next {
            NIL => self.ends(queue).tail = prev,
            next => self.prev[next as usize] = prev,
        }
        self.queue[at] = Queue::Out;
        self.prev[at] = NIL;
        self.next[at] = NIL;
    }
}
