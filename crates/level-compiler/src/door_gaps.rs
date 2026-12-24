// The door-gap warning: which closed doors leave a narrow gap a player can
// see straight through, and where.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 2)

mod silhouette;

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use glam::{DVec2, DVec3};

use crate::format::quake_map::engine_to_map_units;
use crate::map_data::{BrushVolume, MapKinematicMover, MapKinematicWaypoint};
use crate::map_format::MapFormat;
use crate::partition::Aabb;
use crate::partition::occluder_classify::{BrushFrame, brush_polytope};
use crate::partition::occluder_cluster::convex_hull;
use silhouette::{Crossing, End, Outline, Owner, Rect, Uncovered, crossing, visit_uncovered};

/// The widest gap that reads as a door hung short of its frame. A wider one
/// reads as meant to be open.
const NARROW_GAP_M: f64 = 0.10;

/// Solid this near a door's front or back bounds its doorway, as solid
/// beside it does: a slot, or a frame the door overlaps, and not a room's
/// far wall.
const BOUND_REACH_M: f64 = 0.25;

/// How far past a door's edges its doorway is looked for: past
/// [`NARROW_GAP_M`], so a gap just over it measures as wide.
const LOOK_PAST_M: f64 = 0.15;

/// An axis whose vertical component is at least this stands upright.
const UPRIGHT_COS: f64 = 1.0 - 1.0e-6;

/// Two measured gaps this close are the same width.
const SAME_WIDTH_M: f64 = 1.0e-4;

/// The side of the door a gap lies on. `Beside` holds the horizontal axis
/// across the doorway, `false` toward its negative end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Edge {
    Below,
    Above,
    Beside(bool),
}

/// One narrow gap at a door's edge, engine space.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Gap {
    /// From the door toward what bounds the gap.
    pub(crate) toward: DVec3,
    pub(crate) width_m: f64,
    pub(crate) at: DVec3,
}

/// A closed door's gaps, at most one per side of it, the widest there.
#[derive(Debug, Clone)]
pub(crate) struct DoorGaps {
    pub(crate) mover_index: usize,
    pub(crate) gaps: Vec<Gap>,
}

/// Every mover that fills its doorway but for a narrow gap at its edge that
/// shows straight through, each judged at its authored pose: its first
/// waypoint, the only place a closed door hides a room. A mover with one
/// waypoint never hides one, so it is not judged.
pub(crate) fn check(
    static_brushes: &[BrushVolume],
    movers: &[MapKinematicMover],
    waypoints: &[MapKinematicWaypoint],
) -> Vec<DoorGaps> {
    let travels = |mover: &MapKinematicMover| {
        waypoints
            .iter()
            .any(|waypoint| waypoint.name == mover.path && !waypoint.next.is_empty())
    };
    movers
        .iter()
        .enumerate()
        .filter(|(_, mover)| travels(mover))
        .filter_map(|(mover_index, mover)| {
            let others = movers
                .iter()
                .enumerate()
                .filter(|&(index, _)| index != mover_index)
                .flat_map(|(_, other)| &other.brush_volumes);
            let gaps = gaps(&mover.brush_volumes, static_brushes.iter().chain(others))?;
            Some(DoorGaps { mover_index, gaps })
        })
        .collect()
}

/// Warn once per door, naming it and where each of its gaps is.
pub(crate) fn warn(doors: &[DoorGaps], movers: &[MapKinematicMover], format: MapFormat) {
    for door in doors {
        log::warn!("{}", warning(door, &movers[door.mover_index].name, format));
    }
}

/// The gaps of one mover, or `None` when it has none to warn about.
fn gaps<'a>(
    mover: &[BrushVolume],
    solids: impl Iterator<Item = &'a BrushVolume>,
) -> Option<Vec<Gap>> {
    let frame = BrushFrame::of_brushes(mover)?;
    let up = (0..3).find(|&axis| frame.axes[axis].y.abs() >= UPRIGHT_COS)?;
    let (mut thin, mut broad) = ((up + 1) % 3, (up + 2) % 3);
    if frame.extents[broad] < frame.extents[thin] {
        (thin, broad) = (broad, thin);
    }

    let mut reach = Aabb::empty();
    for brush in mover {
        reach.expand_aabb(&brush.aabb);
    }
    let margin = DVec3::splat(BOUND_REACH_M + LOOK_PAST_M);
    let (reach_min, reach_max) = (reach.min - margin, reach.max + margin);
    let near: Vec<&BrushVolume> = solids
        .filter(|brush| {
            brush.aabb.min.cmple(reach_max).all() && brush.aabb.max.cmpge(reach_min).all()
        })
        .collect();

    // Through the thinner axis, unless what bounds the door covers its whole
    // face there, as jambs do for a door deeper than it is wide.
    let view = View::new(&frame, thin, broad, mover, &near);
    if view.face_is_covered() {
        View::new(&frame, broad, thin, mover, &near).gaps()
    } else {
        view.gaps()
    }
}

/// A door and what bounds it, seen along the axis `through` its doorway.
struct View {
    through: DVec3,
    /// The horizontal axis across the doorway, then up.
    plane: [DVec3; 2],
    /// The door's middle along `through`.
    depth: f64,
    face: Rect,
    outlines: Vec<Outline>,
}

impl View {
    fn new(
        frame: &BrushFrame,
        through: usize,
        across: usize,
        mover: &[BrushVolume],
        near: &[&BrushVolume],
    ) -> Self {
        let through_axis = frame.axes[through];
        let plane = [frame.axes[across], DVec3::Y];
        let flat = |p: DVec3| DVec2::new(p.dot(plane[0]), p.dot(plane[1]));
        let depth = frame.center.dot(through_axis);
        let reach = frame.extents[through] * 0.5 + BOUND_REACH_M;

        let mut outlines: Vec<Outline> = Vec::new();
        for brush in mover {
            let corners = brush_polytope(brush).vertices().map(flat).collect();
            outlines.extend(Outline::new(Owner::Mover, convex_hull(corners)));
        }
        let face = Rect::around(
            mover
                .iter()
                .flat_map(|brush| brush_polytope(brush).vertices().collect::<Vec<_>>())
                .map(flat),
        );
        let window = face.grown(LOOK_PAST_M);
        for brush in near {
            let slab = brush_polytope(brush)
                .clip(through_axis, depth + reach)
                .1
                .clip(-through_axis, reach - depth)
                .1;
            let corners = slab.vertices().map(flat).collect();
            outlines.extend(
                Outline::new(Owner::Bound, convex_hull(corners))
                    .filter(|outline| outline.meets(&window)),
            );
        }
        Self {
            through: through_axis,
            plane,
            depth,
            face,
            outlines,
        }
    }

    /// True when what bounds the door covers its whole face.
    fn face_is_covered(&self) -> bool {
        let bounds: Vec<Outline> = self
            .outlines
            .iter()
            .filter(|outline| outline.owner == Owner::Bound)
            .cloned()
            .collect();
        visit_uncovered(&bounds, self.face, |_| ControlFlow::Break(())).is_continue()
    }

    fn gaps(&self) -> Option<Vec<Gap>> {
        // Per edge, its widest gap, and the longest patch of that width.
        let mut widest: BTreeMap<Edge, (f64, f64, DVec2)> = BTreeMap::new();
        let judged = visit_uncovered(&self.outlines, self.face.grown(LOOK_PAST_M), |patch| {
            match self.judge(patch) {
                Patch::NotTheDoors => {}
                Patch::NeverWarns => return ControlFlow::Break(()),
                Patch::Narrow {
                    edge,
                    width,
                    length,
                    at,
                } => {
                    let found = widest.entry(edge).or_insert((width, length, at));
                    if width > found.0 + SAME_WIDTH_M
                        || (width > found.0 - SAME_WIDTH_M && length > found.1)
                    {
                        *found = (width, length, at);
                    }
                }
            }
            ControlFlow::Continue(())
        });
        if judged.is_break() || widest.is_empty() {
            return None;
        }
        Some(
            widest
                .into_iter()
                .map(|(edge, (width_m, _, at))| Gap {
                    toward: match edge {
                        Edge::Below => DVec3::NEG_Y,
                        Edge::Above => DVec3::Y,
                        Edge::Beside(false) => -self.plane[0],
                        Edge::Beside(true) => self.plane[0],
                    },
                    width_m,
                    at: self.plane[0] * at.x + self.plane[1] * at.y + self.through * self.depth,
                })
                .collect(),
        )
    }

    /// What an uncovered patch says of the door, by the shorter of the two
    /// crossings through it that end on the door.
    fn judge(&self, patch: Uncovered) -> Patch {
        let crossings = [0, 1].map(|axis| crossing(&self.outlines, patch.at, axis));
        let shortest = |kind: fn(&Crossing) -> bool| {
            (0..2)
                .filter(|&axis| kind(&crossings[axis]))
                .map(|axis| (crossings[axis].length(), axis))
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let at_edge =
            shortest(|c| c.ends.contains(&End::Solid(Owner::Mover)) && c.ends[0] != c.ends[1]);
        let own = shortest(|c| c.ends == [End::Solid(Owner::Mover); 2]);
        let elsewhere = shortest(|c| c.ends == [End::Solid(Owner::Bound); 2]);

        if let Some((own, _)) = own
            && at_edge.is_none_or(|(edge, _)| own < edge)
        {
            return Patch::NeverWarns;
        }
        let Some((width, axis)) = at_edge else {
            return Patch::NotTheDoors;
        };
        if width > NARROW_GAP_M {
            // A slit under or beside a neighbour, such as the other leaf's
            // gap, runs into the door's edge from the side.
            return match elsewhere {
                Some((slit, _)) if slit <= NARROW_GAP_M => Patch::NotTheDoors,
                _ => Patch::NeverWarns,
            };
        }
        let crossing = crossings[axis];
        let door_is_high = crossing.ends[1] == End::Solid(Owner::Mover);
        let mut at = patch.at;
        at[axis] = (crossing.low + crossing.high) * 0.5;
        Patch::Narrow {
            edge: match (axis, door_is_high) {
                (1, true) => Edge::Below,
                (1, false) => Edge::Above,
                (_, door_is_high) => Edge::Beside(!door_is_high),
            },
            width,
            length: patch.size[1 - axis],
            at,
        }
    }
}

/// What one uncovered patch around a door says of it.
enum Patch {
    /// A view that does not touch the door's edge, such as a vent beside it.
    NotTheDoors,
    /// The door shows through between its own parts, or stands clear of its
    /// doorway: closing a narrow gap at its edge would hide nothing.
    NeverWarns,
    Narrow {
        edge: Edge,
        width: f64,
        /// How far the patch runs along the door's edge.
        length: f64,
        at: DVec2,
    },
}

/// The author's warning for one door, sizes and positions in map units.
fn warning(door: &DoorGaps, name: &str, format: MapFormat) -> String {
    let gaps: Vec<String> = door
        .gaps
        .iter()
        .map(|gap| {
            let width = units(gap.width_m / format.units_to_meters());
            let side = side_name(gap.toward, format);
            let at = engine_to_map_units(gap.at, format)
                .to_array()
                .map(units)
                .join(", ");
            format!("{width} {side} near ({at})")
        })
        .collect();
    format!(
        "[Compiler] Door gap: closed, kinematic_mover `{name}` leaves a narrow gap you can see \
         straight through, so what is behind it keeps drawing. Gaps, in map units: {}. Extend \
         the door or its frame until they meet, or overlap them.",
        gaps.join("; ")
    )
}

/// Which side of the door `toward` points to, in the author's axes.
fn side_name(toward: DVec3, format: MapFormat) -> String {
    let toward = engine_to_map_units(toward, format).normalize();
    if toward.z < -0.5 {
        return "below it".to_owned();
    }
    if toward.z > 0.5 {
        return "above it".to_owned();
    }
    // An axis within 67.5° of the direction names it, so a door turned 45°
    // names two.
    let axes: Vec<String> = [("x", toward.x), ("y", toward.y)]
        .into_iter()
        .filter(|(_, along)| along.abs() > 0.38)
        .map(|(axis, along)| format!("{}{axis}", if along < 0.0 { '-' } else { '+' }))
        .collect();
    format!("on its {} side", axes.join(" "))
}

/// A length or coordinate to the hundredth of a map unit, no trailing zeros.
fn units(value: f64) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

#[cfg(test)]
mod tests;
