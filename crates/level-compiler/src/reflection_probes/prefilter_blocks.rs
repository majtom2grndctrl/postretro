// Prefilter block lookup: a bounding-cone quadtree over the source blocks, so each output texel tests only blocks its lobe may reach.
// See: context/lib/resource_management.md §5.4 (Colour mips)

use glam::Vec3;

use crate::bake_math;

/// Angle added to every node's cone before it may prune, in radians. A
/// node's radius and the lookup's angle to it both pass through `acos` of a
/// rounded dot, which near 0 is off by up to about 5e-4; the slack covers
/// that several times over, so no block the per-block test keeps is ever
/// pruned above it. It only widens what is tested, never what is summed.
const NODE_SLACK: f32 = 4.0e-3;

/// Block-grid edge of a leaf: a leaf holds up to this many blocks squared
/// and tests each in turn. Coarser leaves walk fewer nodes; finer ones test
/// fewer blocks the lobe misses.
const LEAF_EDGE: u32 = 2;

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
    blocks: Vec<BlockCone>,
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
    /// Block indices, ascending.
    Leaf(Vec<u32>),
    /// Indices into `nodes`.
    Inner(Vec<u32>),
}

/// One lobe's floors over a [`BlockTree`]: per node and per block, the dot
/// with its centre below which no member reaches the lobe.
pub(super) struct TreeFloors {
    nodes: Vec<f32>,
    blocks: Vec<f32>,
}

/// The dot with a cone's centre below which nothing within `radius` of it
/// reaches `cutoff` of a lookup.
fn floor(cutoff: f32, radius: f32) -> f32 {
    let reach = cutoff + radius;
    if reach >= std::f32::consts::PI {
        f32::NEG_INFINITY
    } else {
        bake_math::cos(reach)
    }
}

impl BlockTree {
    /// The tree over `blocks`, indexed as given. Blocks missing from the
    /// grid (no texel in the hemisphere) are simply absent.
    pub(super) fn new(blocks: &[BlockCone]) -> Self {
        let mut tree = Self {
            blocks: blocks.to_vec(),
            nodes: Vec::new(),
        };
        let edge = blocks
            .iter()
            .map(|block| block.grid[0].max(block.grid[1]) + 1)
            .max()
            .unwrap_or(0)
            .next_power_of_two()
            .max(LEAF_EDGE);
        let members: Vec<u32> = (0..blocks.len() as u32).collect();
        tree.build(&members, [0, 0], edge);
        tree
    }

    /// Builds the node for the `edge`-square grid region at `origin` holding
    /// `members` (ascending), returning its index, or `None` when it holds
    /// none.
    fn build(&mut self, members: &[u32], origin: [u32; 2], edge: u32) -> Option<u32> {
        if members.is_empty() {
            return None;
        }
        if edge <= LEAF_EDGE {
            let cones = members
                .iter()
                .map(|&block| {
                    let block = self.blocks[block as usize];
                    (block.centre, block.radius)
                })
                .collect::<Vec<_>>();
            let (centre, radius) = bound(&cones);
            return Some(self.push(Node {
                centre,
                radius,
                kind: NodeKind::Leaf(members.to_vec()),
            }));
        }
        let half = edge / 2;
        let mut children = Vec::with_capacity(4);
        for (qy, qx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
            let low = [origin[0] + qx * half, origin[1] + qy * half];
            let inside: Vec<u32> = members
                .iter()
                .copied()
                .filter(|&i| {
                    let [x, y] = self.blocks[i as usize].grid;
                    (low[0]..low[0] + half).contains(&x) && (low[1]..low[1] + half).contains(&y)
                })
                .collect();
            children.extend(self.build(&inside, low, half));
        }
        let cones = children
            .iter()
            .map(|&child| {
                let child = &self.nodes[child as usize];
                (child.centre, child.radius)
            })
            .collect::<Vec<_>>();
        let (centre, radius) = bound(&cones);
        Some(self.push(Node {
            centre,
            radius,
            kind: NodeKind::Inner(children),
        }))
    }

    fn push(&mut self, node: Node) -> u32 {
        self.nodes.push(node);
        self.nodes.len() as u32 - 1
    }

    /// Each node's and block's floor for a lobe cut at `cutoff`. A node's
    /// carries [`NODE_SLACK`]; a block's is exactly the per-block cull,
    /// `cos(cutoff + radius)`, so a block the walk keeps is exactly one the
    /// scan keeps. Computed once per mip, so the walk pays no `cos`.
    pub(super) fn floors(&self, cutoff: f32) -> TreeFloors {
        TreeFloors {
            nodes: self
                .nodes
                .iter()
                .map(|node| floor(cutoff, node.radius + NODE_SLACK))
                .collect(),
            blocks: self
                .blocks
                .iter()
                .map(|block| floor(cutoff, block.radius))
                .collect(),
        }
    }

    /// The blocks whose cones lie within the lobe at `lookup`, by `floors`:
    /// exactly those the per-block cull keeps. Appends their indices to
    /// `out` in no set order, using `stack` as scratch. Returns the blocks
    /// tested, kept or not.
    pub(super) fn survivors(
        &self,
        lookup: Vec3,
        floors: &TreeFloors,
        stack: &mut Vec<u32>,
        out: &mut Vec<u32>,
    ) -> usize {
        let Some(root) = self.nodes.len().checked_sub(1) else {
            return 0;
        };
        let mut tested = 0;
        stack.clear();
        // The root is pushed last.
        stack.push(root as u32);
        while let Some(index) = stack.pop() {
            let node = &self.nodes[index as usize];
            if lookup.dot(node.centre) < floors.nodes[index as usize] {
                continue;
            }
            match &node.kind {
                NodeKind::Leaf(members) => {
                    tested += members.len();
                    out.extend(members.iter().copied().filter(|&block| {
                        lookup.dot(self.blocks[block as usize].centre)
                            >= floors.blocks[block as usize]
                    }));
                }
                NodeKind::Inner(children) => stack.extend(children.iter().copied()),
            }
        }
        tested
    }
}

/// A cone holding every one of `cones` (centre, radius): their centres'
/// normalised sum, out to the farthest member's edge. Members spread around
/// the sphere bound nothing, so the cone takes `PI` and never prunes.
fn bound(cones: &[(Vec3, f32)]) -> (Vec3, f32) {
    let sum: Vec3 = cones.iter().map(|&(centre, _)| centre).sum();
    let length = sum.length();
    if length <= 1.0e-3 {
        return (Vec3::Y, std::f32::consts::PI);
    }
    let centre = sum / length;
    let radius = cones
        .iter()
        .map(|&(member, radius)| bake_math::acos(centre.dot(member).clamp(-1.0, 1.0)) + radius)
        .fold(0.0f32, f32::max);
    (centre, radius)
}
