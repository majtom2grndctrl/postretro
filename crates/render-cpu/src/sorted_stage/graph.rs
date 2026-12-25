// The draws-before graph over a frame's units, and its walk into one order
// that keeps every pair outside a ring true.
// See: context/lib/rendering_pipeline.md §7.3a

const UNSEEN: u32 = u32::MAX;
const WORD_BITS: usize = u64::BITS as usize;

/// One unit's place in the depth-first walk.
#[derive(Debug, Clone, Copy)]
struct Frame {
    node: u32,
    word: u32,
    /// Predecessors in `word` still to visit.
    bits: u64,
}

/// A bit per ordered pair, and the walk's buffers.
#[derive(Debug, Default)]
pub(super) struct DrawGraph {
    nodes: usize,
    row_words: usize,
    /// Row `n` holds the units that draw before unit `n`.
    before: Vec<u64>,
    seen: Vec<u32>,
    low: Vec<u32>,
    on_stack: Vec<bool>,
    stack: Vec<u32>,
    frames: Vec<Frame>,
}

impl DrawGraph {
    pub(super) fn reset(&mut self, nodes: usize) {
        self.nodes = nodes;
        self.row_words = nodes.div_ceil(WORD_BITS);
        self.before.clear();
        self.before.resize(nodes * self.row_words, 0);
    }

    /// `under` draws before `over`.
    pub(super) fn draws_before(&mut self, under: usize, over: usize) {
        self.before[over * self.row_words + under / WORD_BITS] |= 1 << (under % WORD_BITS);
    }

    /// Append every unit to `order`, each after all that draw before it.
    /// Units no order can satisfy, a strongly connected ring, come out side
    /// by side, handed to `settle_ring` to arrange; the rest of the order is
    /// true around them. Tarjan's walk, iterative: it finishes a component
    /// only once every predecessor's is out.
    pub(super) fn order_into(
        &mut self,
        order: &mut Vec<u32>,
        mut settle_ring: impl FnMut(&mut [u32]),
    ) {
        self.seen.clear();
        self.seen.resize(self.nodes, UNSEEN);
        self.low.clear();
        self.low.resize(self.nodes, 0);
        self.on_stack.clear();
        self.on_stack.resize(self.nodes, false);
        self.stack.clear();
        self.frames.clear();
        let mut visited = 0;
        for root in 0..self.nodes as u32 {
            if self.seen[root as usize] != UNSEEN {
                continue;
            }
            self.enter(root, &mut visited);
            while let Some(&Frame { node, .. }) = self.frames.last() {
                if let Some(next) = self.next_before() {
                    if self.seen[next as usize] == UNSEEN {
                        self.enter(next, &mut visited);
                    } else if self.on_stack[next as usize] {
                        self.lower(node, self.seen[next as usize]);
                    }
                    continue;
                }
                self.frames.pop();
                if let Some(&Frame { node: parent, .. }) = self.frames.last() {
                    self.lower(parent, self.low[node as usize]);
                }
                if self.low[node as usize] == self.seen[node as usize] {
                    let start = order.len();
                    while let Some(member) = self.stack.pop() {
                        self.on_stack[member as usize] = false;
                        order.push(member);
                        if member == node {
                            break;
                        }
                    }
                    let ring = &mut order[start..];
                    if ring.len() > 1 {
                        settle_ring(ring);
                    }
                }
            }
        }
    }

    fn enter(&mut self, node: u32, visited: &mut u32) {
        self.seen[node as usize] = *visited;
        self.low[node as usize] = *visited;
        *visited += 1;
        self.on_stack[node as usize] = true;
        self.stack.push(node);
        self.frames.push(Frame {
            node,
            word: 0,
            bits: self.before[node as usize * self.row_words],
        });
    }

    fn lower(&mut self, node: u32, to: u32) {
        let low = &mut self.low[node as usize];
        *low = (*low).min(to);
    }

    /// The walk's next unvisited edge out of its last frame.
    fn next_before(&mut self) -> Option<u32> {
        let frame = self.frames.last_mut()?;
        while frame.bits == 0 {
            frame.word += 1;
            if frame.word as usize >= self.row_words {
                return None;
            }
            frame.bits = self.before[frame.node as usize * self.row_words + frame.word as usize];
        }
        let bit = frame.bits.trailing_zeros();
        frame.bits &= frame.bits - 1;
        Some(frame.word * u64::BITS + bit)
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.before.capacity()
            + self.seen.capacity()
            + self.low.capacity()
            + self.on_stack.capacity()
            + self.stack.capacity()
            + self.frames.capacity()
    }
}
