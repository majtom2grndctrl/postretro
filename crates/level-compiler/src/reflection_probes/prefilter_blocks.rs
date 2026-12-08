// Prefilter block lookup: a bounding-cone quadtree over the source blocks, so each output texel visits only blocks its lobe may reach.
// See: context/lib/resource_management.md §5.4 (Colour mips)

use glam::Vec3;

/// Angle added to every node's cone before it may prune, in radians. A
/// node's radius and the lookup's angle to it both pass through `acos` of a
/// rounded dot, which near 0 is off by up to about 5e-4; the slack covers
/// that several times over, so no block the per-block test keeps is ever
/// pruned above it. It only widens what is visited, never what is summed.
const NODE_SLACK: f32 = 4.0e-3;

/// One source block as the tree reads it: its place on the block grid and
/// its bounding cone.
#[derive(Debug, Clone, Copy)]
pub(super) struct BlockCone {
    pub(super) grid: [u32; 2],
    pub(super) centre: Vec3,
    /// The largest angle from `centre` to a member texel, in radians.
    pub(super) radius: f32,
}

/// A quadtree over the block grid, each node bounding its blocks' cones.
/// The grid is the octahedral tile's, so a node's blocks are neighbours on
/// the sphere and its cone stays tight.
pub(super) struct BlockTree {
    nodes: Vec<Node>,
}

struct Node {
    centre: Vec3,
    /// Every member block lies wholly within this angle of `centre`;
    /// `PI` or more never prunes.
    radius: f32,
    kind: NodeKind,
}

enum NodeKind {
    Block(u32),
    /// Indices into `nodes`.
    Inner(Vec<u32>),
}

impl BlockTree {
    /// The tree over `blocks`, indexed as given. Blocks missing from the
    /// grid (no texel in the hemisphere) are simply absent.
    pub(super) fn new(blocks: &[BlockCone]) -> Self {
        let mut tree = Self { nodes: Vec::new() };
        let edge = blocks
            .iter()
            .map(|block| block.grid[0].max(block.grid[1]) + 1)
            .max()
            .unwrap_or(0)
            .next_power_of_two();
        let members: Vec<u32> = (0..blocks.len() as u32).collect();
        tree.build(blocks, &members, [0, 0], edge);
        tree
    }

    /// Builds the node for the `edge`-square grid region at `origin` holding
    /// `members`, returning its index, or `None` when it holds none.
    fn build(
        &mut self,
        blocks: &[BlockCone],
        members: &[u32],
        origin: [u32; 2],
        edge: u32,
    ) -> Option<u32> {
        match members {
            [] => None,
            [only] if edge <= 1 => {
                let block = blocks[*only as usize];
                Some(self.push(Node {
                    centre: block.centre,
                    radius: block.radius,
                    kind: NodeKind::Block(*only),
                }))
            }
            _ => {
                let half = edge / 2;
                let mut children = Vec::with_capacity(4);
                for (qy, qx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let low = [origin[0] + qx * half, origin[1] + qy * half];
                    let inside: Vec<u32> = members
                        .iter()
                        .copied()
                        .filter(|&i| {
                            let [x, y] = blocks[i as usize].grid;
                            (low[0]..low[0] + half).contains(&x)
                                && (low[1]..low[1] + half).contains(&y)
                        })
                        .collect();
                    children.extend(self.build(blocks, &inside, low, half));
                }
                let sum: Vec3 = children
                    .iter()
                    .map(|&child| self.nodes[child as usize].centre)
                    .sum();
                let length = sum.length();
                let centre = if length > 1.0e-3 { sum / length } else { Vec3::Y };
                let radius = if length > 1.0e-3 {
                    children
                        .iter()
                        .map(|&child| {
                            let child = &self.nodes[child as usize];
                            centre.dot(child.centre).clamp(-1.0, 1.0).acos() + child.radius
                        })
                        .fold(0.0f32, f32::max)
                } else {
                    std::f32::consts::PI
                };
                Some(self.push(Node {
                    centre,
                    radius,
                    kind: NodeKind::Inner(children),
                }))
            }
        }
    }

    fn push(&mut self, node: Node) -> u32 {
        self.nodes.push(node);
        self.nodes.len() as u32 - 1
    }

    /// Every block whose cone may lie within `cutoff` of `lookup`, by the
    /// node cones alone: a superset of the blocks the per-block test keeps.
    /// Appends their indices to `out` in no set order.
    pub(super) fn candidates(&self, lookup: Vec3, cutoff: f32, out: &mut Vec<u32>) {
        let Some(root) = self.nodes.len().checked_sub(1) else {
            return;
        };
        // The root is pushed last.
        let mut stack = vec![root as u32];
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index as usize];
            let reach = cutoff + node.radius + NODE_SLACK;
            if reach < std::f32::consts::PI && lookup.dot(node.centre) < reach.cos() {
                continue;
            }
            match &node.kind {
                NodeKind::Block(block) => out.push(*block),
                NodeKind::Inner(children) => stack.extend(children.iter().copied()),
            }
        }
    }
}
