// One pool's mandatory and visible items with neither a place nor held room, kept as state changes, so room is held per changed target and retried after a free.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)
//
// An item joins when it becomes mandatory or visible, loses its place, or
// gives up its room while still wanted, and leaves when any of those undo. It
// joins as an arrival. The room-holding pass sorts the arrivals since the last
// pass tallest first and queues them untried, behind what an earlier pass left
// untried, then tries from that queue's head: what the budget did not reach
// goes before later arrivals, and no pass sorts more than what arrived and
// the retries it names.
//
// A try that finds no room moves the item to the back of the tried queue,
// stamped with the pool's free count. The shelf allocator is monotone: with
// nothing freed, no layer added and no allocator swapped in, a shape that
// found no room finds none after more allocations either. So a tried item is
// worth trying again only once the free count passes its stamp, and the queue,
// stamped in order, holds those items at its front.

/// Ends a list, and marks an item linked into none.
const NIL: u32 = u32::MAX;

use super::gated::Gated;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Queue {
    Out,
    /// Joined since the last room-holding pass, in no order.
    Arrived,
    /// Queued by a pass, in the order the next passes try them.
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

/// One item's membership: wanted, which list, its neighbours there, and
/// the free count when its last try found no room.
#[derive(Debug, Clone, Copy)]
struct Link {
    wanted: bool,
    queue: Queue,
    prev: u32,
    next: u32,
    tried_at: u64,
}

const UNLINKED: Link = Link {
    wanted: false,
    queue: Queue::Out,
    prev: NIL,
    next: NIL,
    tried_at: 0,
};

#[derive(Debug, Clone)]
pub(super) struct Roomless {
    links: Gated<Link>,
    arrived: Ends,
    untried: Ends,
    tried: Ends,
    /// Bumped whenever the pool may hold more free room than before: a free,
    /// a growth, or an allocator swapped in.
    freed: u64,
}

/// A reset's undo: the lists as they stood.
#[derive(Debug)]
pub(super) struct RoomlessLists {
    arrived: Ends,
    untried: Ends,
    tried: Ends,
}

impl Roomless {
    pub(super) fn new(items: usize) -> Self {
        Self {
            links: Gated::new(items, UNLINKED),
            arrived: EMPTY,
            untried: EMPTY,
            tried: EMPTY,
            freed: 0,
        }
    }

    /// Nothing wanted and nothing listed, in constant work. The free count
    /// runs on: no stamp passes it.
    pub(super) fn reset(&mut self, in_place: bool) -> RoomlessLists {
        self.links.reset(in_place);
        RoomlessLists {
            arrived: std::mem::replace(&mut self.arrived, EMPTY),
            untried: std::mem::replace(&mut self.untried, EMPTY),
            tried: std::mem::replace(&mut self.tried, EMPTY),
        }
    }

    pub(super) fn undo_reset(&mut self, lists: RoomlessLists) {
        self.links.undo_reset();
        self.arrived = lists.arrived;
        self.untried = lists.untried;
        self.tried = lists.tried;
    }

    pub(super) fn settle(&mut self) {
        self.links.settle();
    }

    /// Whether every wanted item has a place or held room.
    pub(super) fn is_empty(&self) -> bool {
        [self.arrived, self.untried, self.tried]
            .iter()
            .all(|list| list.head == NIL)
    }

    fn link(&self, item: u32) -> Link {
        self.links.get(item as usize)
    }

    pub(super) fn is_wanted(&self, item: u32) -> bool {
        self.link(item).wanted
    }

    pub(super) fn set_wanted(&mut self, item: u32, wanted: bool) {
        self.links
            .update(item as usize, |link| link.wanted = wanted);
    }

    pub(super) fn note_freed(&mut self) {
        self.freed += 1;
    }

    /// Link `item` in when it has just become roomless, out when it no
    /// longer is. Constant work.
    pub(super) fn sync(&mut self, item: u32, member: bool) {
        match (self.link(item).queue, member) {
            (Queue::Out, true) => self.push_back(Queue::Arrived, item),
            (Queue::Arrived | Queue::Untried | Queue::Tried, false) => self.unlink(item),
            _ => {}
        }
    }

    /// Unlink every arrival since the last pass into `out`, in no order.
    /// Work: what it takes.
    pub(super) fn take_arrivals(&mut self, out: &mut Vec<u32>) {
        while self.arrived.head != NIL {
            let item = self.arrived.head;
            self.unlink(item);
            out.push(item);
        }
    }

    /// Queue `items`, taken arrivals, untried in their order, behind every
    /// item an earlier pass left untried. Work: the items.
    pub(super) fn queue_untried(&mut self, items: &[u32]) {
        for &item in items {
            debug_assert_eq!(self.link(item).queue, Queue::Out, "a taken arrival");
            self.push_back(Queue::Untried, item);
        }
    }

    /// The untried item the pass tries next. It stays queued until its try:
    /// a room hold unlinks it, a fruitless try moves it to the tried queue.
    pub(super) fn next_untried(&self) -> Option<u32> {
        (self.untried.head != NIL).then_some(self.untried.head)
    }

    /// Name into `out` the tried items a free since their try may seat, from
    /// the tried queue's head, at most `limit` of them. They stay linked,
    /// stamped, until their try: whatever takes one, a seat or a room hold,
    /// reads its stamp first, as a place does, so that step's undo returns
    /// it to the tried queue. Work: what it names.
    pub(super) fn due_retries(&self, out: &mut Vec<u32>, limit: usize) {
        let mut at = self.tried.head;
        let mut named = 0;
        while named < limit && at != NIL && self.link(at).tried_at < self.freed {
            out.push(at);
            named += 1;
            at = self.link(at).next;
        }
    }

    /// The whole-walk reference's take: unlink every untried item and every
    /// arrival, then name every due retry, into `out`. Returns how many
    /// untried items and arrivals lead `out`'s new entries.
    #[cfg(test)]
    pub(super) fn take_candidates(&mut self, out: &mut Vec<u32>) -> usize {
        let start = out.len();
        while let Some(item) = self.next_untried() {
            self.unlink(item);
            out.push(item);
        }
        self.take_arrivals(out);
        let untried = out.len() - start;
        self.due_retries(out, usize::MAX);
        untried
    }

    /// `item`, a candidate tried, found no room: it waits for a free, at the
    /// back of the tried queue.
    pub(super) fn mark_tried(&mut self, item: u32) {
        if self.link(item).queue != Queue::Out {
            self.unlink(item);
        }
        let freed = self.freed;
        self.links
            .update(item as usize, |link| link.tried_at = freed);
        self.push_back(Queue::Tried, item);
    }

    /// The free count at `item`'s last fruitless try while it waits in the
    /// tried queue; `None` in any other state.
    pub(super) fn tried_stamp(&self, item: u32) -> Option<u64> {
        let link = self.link(item);
        (link.queue == Queue::Tried).then_some(link.tried_at)
    }

    /// Undo of a place or a seat that took `item` out of the tried queue,
    /// once its detach or its room's return linked it as an arrival: it
    /// waits in the tried queue again, stamped `stamp`, where the queue's
    /// order keeps it. Due, it goes in front with the other due items; not
    /// due, its stamp is the free count, at least every other stamp, and it
    /// goes last. Constant work.
    pub(super) fn restore_tried(&mut self, item: u32, stamp: u64) {
        if !matches!(self.link(item).queue, Queue::Arrived | Queue::Untried) {
            return;
        }
        self.unlink(item);
        self.links
            .update(item as usize, |link| link.tried_at = stamp);
        if stamp < self.freed {
            self.push_front(Queue::Tried, item);
        } else {
            self.push_back(Queue::Tried, item);
        }
    }

    /// Whether `item` waits in the tried queue rather than untried, an
    /// arrival among them, with its stamp; `None` when it waits in neither.
    #[cfg(test)]
    pub(super) fn queue_of(&self, item: u32) -> Option<(bool, u64)> {
        let link = self.link(item);
        match link.queue {
            Queue::Out => None,
            Queue::Arrived | Queue::Untried => Some((false, link.tried_at)),
            Queue::Tried => Some((true, link.tried_at)),
        }
    }

    /// Tried items a free since their try makes worth trying again.
    #[cfg(test)]
    pub(super) fn retries_due(&self) -> usize {
        let mut due = 0;
        let mut at = self.tried.head;
        while at != NIL && self.link(at).tried_at < self.freed {
            due += 1;
            at = self.link(at).next;
        }
        due
    }

    /// Every linked item, ascending: the roomless set itself.
    #[cfg(test)]
    pub(super) fn members(&self) -> Vec<u32> {
        (0..self.links.len() as u32)
            .filter(|&item| self.link(item).queue != Queue::Out)
            .collect()
    }

    #[cfg(test)]
    pub(super) fn capacities(&self) -> [usize; 1] {
        [self.links.capacity()]
    }

    fn ends(&mut self, queue: Queue) -> &mut Ends {
        match queue {
            Queue::Arrived => &mut self.arrived,
            Queue::Untried => &mut self.untried,
            Queue::Tried => &mut self.tried,
            Queue::Out => unreachable!("an unlinked item has no list"),
        }
    }

    fn push_back(&mut self, queue: Queue, item: u32) {
        let tail = self.ends(queue).tail;
        self.links.update(item as usize, |link| {
            link.queue = queue;
            link.prev = tail;
            link.next = NIL;
        });
        match tail {
            NIL => self.ends(queue).head = item,
            tail => self.links.update(tail as usize, |link| link.next = item),
        }
        self.ends(queue).tail = item;
    }

    fn push_front(&mut self, queue: Queue, item: u32) {
        let head = self.ends(queue).head;
        self.links.update(item as usize, |link| {
            link.queue = queue;
            link.prev = NIL;
            link.next = head;
        });
        match head {
            NIL => self.ends(queue).tail = item,
            head => self.links.update(head as usize, |link| link.prev = item),
        }
        self.ends(queue).head = item;
    }

    fn unlink(&mut self, item: u32) {
        let Link {
            queue, prev, next, ..
        } = self.link(item);
        match prev {
            NIL => self.ends(queue).head = next,
            prev => self.links.update(prev as usize, |link| link.next = next),
        }
        match next {
            NIL => self.ends(queue).tail = prev,
            next => self.links.update(next as usize, |link| link.prev = prev),
        }
        self.links.update(item as usize, |link| {
            link.queue = Queue::Out;
            link.prev = NIL;
            link.next = NIL;
        });
    }
}
