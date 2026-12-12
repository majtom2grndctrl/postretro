// The leak test: which seeds the outside reaches through the full tree's
// portals, each one's path out, the build's per-entity warning and its
// `--fail-on-leak` gate.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 6) · §Read surface

use glam::DVec3;

use crate::map_data::{BrushVolume, LeakSeed};
use crate::partition::{Aabb, BspChild, BspTree};
use crate::visibility::{ExteriorProbe, VoidReach};

/// A seed on, or within this distance of, a face counts as in the empty
/// space beside it: a `player_spawn` resting on a floor, a light flush on a
/// wall. The buried-light test draws the same line.
pub(crate) const SEED_SURFACE_TOLERANCE_METERS: f64 =
    crate::buried_lights::BURIED_LIGHT_SURFACE_TOLERANCE_METERS;

/// A point counts as outside the map's brush bounds only past this distance,
/// so a portal centre on the bounds' face, in an opening cut through the
/// outermost wall, stays on the path.
pub(crate) const BOUNDS_TOLERANCE_METERS: f64 = 1.0e-3;

/// What the leak test found for one seed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SeedOutcome {
    /// The outside does not reach it.
    Sealed,
    /// The outside reaches it. The path is the centres of the portals a
    /// shortest chain of empty leaves crosses from the seed toward the
    /// outside, stopping before the first centre outside the map's brush
    /// bounds. It is empty when the seed already lies in the void or at its
    /// edge.
    Leaks { path: Vec<DVec3> },
    /// The seed lies outside the map's brush bounds: it leaks, with no path.
    Outside,
    /// The seed lies in solid, so it tests nothing.
    Solid,
}

impl SeedOutcome {
    pub(crate) fn leaks(&self) -> bool {
        matches!(self, Self::Leaks { .. } | Self::Outside)
    }
}

/// The leak test over a set of seeds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LeakCheck {
    /// The outside probe lands in solid, so no seed was tested and
    /// [`Self::outcomes`] is empty.
    pub(crate) probe_in_solid: bool,
    /// One per seed, in the order given.
    pub(crate) outcomes: Vec<SeedOutcome>,
}

/// Test every point against the void flood of `tree`.
pub(crate) fn check(
    tree: &BspTree,
    reach: &VoidReach,
    brushes: &[BrushVolume],
    points: impl IntoIterator<Item = DVec3>,
) -> LeakCheck {
    if reach.probe() == ExteriorProbe::Solid {
        return LeakCheck {
            probe_in_solid: true,
            outcomes: Vec::new(),
        };
    }
    let bounds = brush_bounds(brushes);
    LeakCheck {
        probe_in_solid: false,
        outcomes: points
            .into_iter()
            .map(|point| test_point(tree, reach, &bounds, point))
            .collect(),
    }
}

/// The union of every world brush's bounds; empty with no brush.
fn brush_bounds(brushes: &[BrushVolume]) -> Aabb {
    let mut bounds = Aabb::empty();
    for brush in brushes {
        bounds.expand_aabb(&brush.aabb);
    }
    bounds
}

fn outside(bounds: &Aabb, point: DVec3) -> bool {
    let slack = DVec3::splat(BOUNDS_TOLERANCE_METERS);
    !bounds.is_valid()
        || point.cmplt(bounds.min - slack).any()
        || point.cmpgt(bounds.max + slack).any()
}

fn test_point(tree: &BspTree, reach: &VoidReach, bounds: &Aabb, point: DVec3) -> SeedOutcome {
    if !point.is_finite() || outside(bounds, point) {
        return SeedOutcome::Outside;
    }
    let empty: Vec<usize> = leaves_near(tree, point, SEED_SURFACE_TOLERANCE_METERS)
        .into_iter()
        .filter(|&leaf| !tree.leaves[leaf].is_solid)
        .collect();
    if empty.is_empty() {
        return SeedOutcome::Solid;
    }
    // A seed on a plane between empty leaves leaks by the nearest of them
    // to the outside; ties take the lowest leaf, so runs agree.
    let nearest = empty
        .iter()
        .filter_map(|&leaf| reach.depth(leaf).map(|depth| (depth, leaf)))
        .min();
    match nearest {
        None => SeedOutcome::Sealed,
        Some((_, leaf)) => SeedOutcome::Leaks {
            path: reach
                .path_out(leaf)
                .into_iter()
                .take_while(|&centre| !outside(bounds, centre))
                .collect(),
        },
    }
}

/// Every leaf the ball of `radius` around `center` can touch, in descent
/// order. The descent visits both children of a node whose plane passes
/// within `radius`, as the buried-light test does.
fn leaves_near(tree: &BspTree, center: DVec3, radius: f64) -> Vec<usize> {
    if tree.leaves.is_empty() {
        return Vec::new();
    }
    if tree.nodes.is_empty() {
        return vec![0];
    }
    let mut leaves = Vec::new();
    let mut stack = vec![BspChild::Node(0)];
    while let Some(child) = stack.pop() {
        match child {
            BspChild::Leaf(index) => leaves.push(index),
            BspChild::Node(index) => {
                let node = &tree.nodes[index];
                let distance = center.dot(node.plane_normal) - node.plane_distance;
                if distance >= -radius {
                    stack.push(node.front.clone());
                }
                if distance <= radius {
                    stack.push(node.back.clone());
                }
            }
        }
    }
    leaves.sort_unstable();
    leaves.dedup();
    leaves
}

/// Warn once per leaking seed, naming it as its source does. In-solid seeds
/// and a probe in solid are not leaks; the probe's own warning stays with
/// the exterior flood.
pub(crate) fn warn_leaks(check: &LeakCheck, seeds: &[LeakSeed]) {
    for (outcome, seed) in check.outcomes.iter().zip(seeds) {
        match outcome {
            SeedOutcome::Leaks { .. } => log::warn!(
                "[Compiler] Leak: {} is reachable from outside the map, so the faces around \
                 it are dropped. Run `postretro map leaks` on the map for its path out.",
                seed.source_label
            ),
            SeedOutcome::Outside => log::warn!(
                "[Compiler] Leak: {} lies outside the map's brushes.",
                seed.source_label
            ),
            SeedOutcome::Sealed | SeedOutcome::Solid => {}
        }
    }
}

/// `--fail-on-leak`: a build with a leaking seed fails naming each one, and
/// so does one whose outside probe lands in solid, since a gate that cannot
/// tell does not pass.
pub(crate) fn fail_on_leak(check: &LeakCheck, seeds: &[LeakSeed]) -> anyhow::Result<()> {
    if check.probe_in_solid {
        anyhow::bail!(
            "--fail-on-leak: the outside probe landed in solid, so the build cannot tell \
             whether the map leaks"
        );
    }
    let leaking: Vec<&str> = check
        .outcomes
        .iter()
        .zip(seeds)
        .filter(|(outcome, _)| outcome.leaks())
        .map(|(_, seed)| seed.source_label.as_str())
        .collect();
    if !leaking.is_empty() {
        anyhow::bail!(
            "--fail-on-leak: the outside reaches {} point entit{}: {}",
            leaking.len(),
            if leaking.len() == 1 { "y" } else { "ies" },
            leaking.join("; ")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
