// The leak test: which seeds the outside reaches through the full tree's
// portals, each one's path out and the see-through brushes it crosses, the
// build's per-entity warning and its `--fail-on-leak` gate.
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

/// A way out crosses a brush it runs inside for more than this, so one that
/// only touches a corner does not.
const CROSSING_MIN_METERS: f64 = 1.0e-4;

/// A way out this close to a brush's plane is inside it, so one running along
/// the face two panes share crosses both.
const CROSSING_PLANE_SLACK_METERS: f64 = 1.0e-6;

/// What the leak test found for one seed.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SeedOutcome {
    /// The outside does not reach it.
    Sealed,
    /// The outside reaches it. The path is the centres of the portals a
    /// shortest chain of empty leaves crosses from the seed toward the
    /// outside, stopping before the first centre outside the map's brush
    /// bounds. It is empty when the seed already lies in the void or at its
    /// edge, and when every brush is see-through: with nothing solid there are
    /// no portals, and the way out is a straight line. `see_through` holds the
    /// see-through brushes that way out crosses, by index, nearest the seed
    /// first: they seal nothing, so where they are all that closes the map,
    /// one of them is the leak.
    Leaks {
        path: Vec<DVec3>,
        see_through: Vec<usize>,
    },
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

/// Test every point against the void flood of `tree`, built without the
/// brushes `see_through` flags.
pub(crate) fn check(
    tree: &BspTree,
    reach: &VoidReach,
    brushes: &[BrushVolume],
    see_through: &[bool],
    points: impl IntoIterator<Item = DVec3>,
) -> LeakCheck {
    if reach.probe() == ExteriorProbe::Solid {
        return LeakCheck {
            probe_in_solid: true,
            outcomes: Vec::new(),
        };
    }
    let bounds = brush_bounds(brushes);
    let panes: Vec<(usize, &BrushVolume)> = brushes
        .iter()
        .enumerate()
        .filter(|&(brush, _)| see_through[brush])
        .collect();
    LeakCheck {
        probe_in_solid: false,
        outcomes: points
            .into_iter()
            .map(|point| test_point(tree, reach, &bounds, &panes, point))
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

fn test_point(
    tree: &BspTree,
    reach: &VoidReach,
    bounds: &Aabb,
    panes: &[(usize, &BrushVolume)],
    point: DVec3,
) -> SeedOutcome {
    if !point.is_finite() || outside(bounds, point) {
        return SeedOutcome::Outside;
    }
    // Only solid brushes shape the tree, so a map of see-through ones has no
    // leaves. Everything inside its bounds is open to the void: go straight
    // to a point past their high corner, where the probe stands in other maps.
    if tree.leaves.is_empty() {
        let past = bounds.max + DVec3::ONE;
        return SeedOutcome::Leaks {
            path: Vec::new(),
            see_through: crossed(panes, point, &[], Some(past)),
        };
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
        Some((_, leaf)) => {
            let mut path = reach.path_out(leaf);
            let see_through = crossed(panes, point, &path, reach.probe_point());
            let shown = path
                .iter()
                .take_while(|&&centre| !outside(bounds, centre))
                .count();
            path.truncate(shown);
            SeedOutcome::Leaks { path, see_through }
        }
    }
}

/// The brushes of `panes` the way out crosses, in the order it does: from
/// `seed` through every portal centre of `path` to `probe`. It takes the
/// whole path, not the part a report shows: a pane flush with the outer face
/// of an opening lies past the last centre inside the map's bounds.
fn crossed(
    panes: &[(usize, &BrushVolume)],
    seed: DVec3,
    path: &[DVec3],
    probe: Option<DVec3>,
) -> Vec<usize> {
    let mut crossed: Vec<usize> = Vec::new();
    if panes.is_empty() {
        return crossed;
    }
    let stops: Vec<DVec3> = std::iter::once(seed)
        .chain(path.iter().copied())
        .chain(probe)
        .collect();
    for leg in stops.windows(2) {
        let mut on_leg: Vec<(f64, usize)> = panes
            .iter()
            .filter(|(brush, _)| !crossed.contains(brush))
            .filter_map(|&(brush, volume)| Some((enters_at(volume, leg[0], leg[1])?, brush)))
            .collect();
        on_leg.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        crossed.extend(on_leg.into_iter().map(|(_, brush)| brush));
    }
    crossed
}

/// How far along the segment from `a` to `b`, in metres, it enters `brush`;
/// `None` when it does not cross it.
fn enters_at(brush: &BrushVolume, a: DVec3, b: DVec3) -> Option<f64> {
    let length = a.distance(b);
    let (mut enter, mut leave) = (0.0_f64, length);
    if length <= CROSSING_MIN_METERS || brush.planes.is_empty() {
        return None;
    }
    let direction = (b - a) / length;
    for plane in &brush.planes {
        let outside_by = a.dot(plane.normal) - plane.distance - CROSSING_PLANE_SLACK_METERS;
        let slope = direction.dot(plane.normal);
        if slope.abs() < 1.0e-12 {
            if outside_by > 0.0 {
                return None;
            }
        } else if slope > 0.0 {
            leave = leave.min(-outside_by / slope);
        } else {
            enter = enter.max(-outside_by / slope);
        }
    }
    (leave - enter > CROSSING_MIN_METERS).then_some(enter)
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

/// Warn once per leaking seed, naming it as its source does, and the
/// see-through brushes its way out crosses, as `brush_name` names them.
/// In-solid seeds and a probe in solid are not leaks; the probe's own warning
/// stays with the exterior flood.
pub(crate) fn warn_leaks(
    check: &LeakCheck,
    seeds: &[LeakSeed],
    brush_name: &dyn Fn(usize) -> String,
) {
    for (outcome, seed) in check.outcomes.iter().zip(seeds) {
        match outcome {
            SeedOutcome::Leaks { see_through, .. } => {
                let through = if see_through.is_empty() {
                    String::new()
                } else {
                    format!(
                        " Its way out crosses a see-through brush, which seals nothing: {}. \
                         If one of these is all that closes an opening, put an opaque brush \
                         behind it.",
                        brush_names(see_through, brush_name)
                    )
                };
                log::warn!(
                    "[Compiler] Leak: {} is reachable from outside the map, so the faces around \
                     it are dropped. Run `postretro map leaks` on the map for its path out.\
                     {through}",
                    seed.source_label
                )
            }
            SeedOutcome::Outside => log::warn!(
                "[Compiler] Leak: {} lies outside the map's brushes.",
                seed.source_label
            ),
            SeedOutcome::Sealed | SeedOutcome::Solid => {}
        }
    }
}

fn brush_names(brushes: &[usize], brush_name: &dyn Fn(usize) -> String) -> String {
    let names: Vec<String> = brushes.iter().map(|&brush| brush_name(brush)).collect();
    names.join(", ")
}

/// `--fail-on-leak`: a build with a leaking seed fails naming each one and
/// the see-through brushes its way out crosses, and so does one whose outside
/// probe lands in solid, since a gate that cannot tell does not pass.
pub(crate) fn fail_on_leak(
    check: &LeakCheck,
    seeds: &[LeakSeed],
    brush_name: &dyn Fn(usize) -> String,
) -> anyhow::Result<()> {
    if check.probe_in_solid {
        anyhow::bail!(
            "--fail-on-leak: the outside probe landed in solid, so the build cannot tell \
             whether the map leaks"
        );
    }
    let leaking: Vec<String> = check
        .outcomes
        .iter()
        .zip(seeds)
        .filter(|(outcome, _)| outcome.leaks())
        .map(|(outcome, seed)| match outcome {
            SeedOutcome::Leaks { see_through, .. } if !see_through.is_empty() => format!(
                "{} through see-through {}",
                seed.source_label,
                brush_names(see_through, brush_name)
            ),
            _ => seed.source_label.clone(),
        })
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
mod see_through_tests;
#[cfg(test)]
mod tests;
