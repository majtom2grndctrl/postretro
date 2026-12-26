// The door-gap warning: which closed doors leave a narrow gap a player can
// see straight through, and where.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 5)

mod silhouette;

use std::collections::BTreeMap;
use std::ops::ControlFlow;

use glam::{DVec2, DVec3};

use crate::format::quake_map::engine_to_map_units;
use crate::map_data::{BrushVolume, MapKinematicMover};
use crate::map_format::MapFormat;
use crate::partition::Aabb;
use crate::partition::occluder_classify::{
    BrushFrame, axis_order, brush_polytope, canonical_direction,
};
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

/// A side whose unit normal rises or falls by no more than this stands
/// upright.
const UPRIGHT_SLOPE: f64 = 1.0e-3;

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
///
/// A brush `is_see_through` names bounds no gap, since the room shows through
/// it, and a mover made of one hides nothing, so it is not judged either.
pub(crate) fn check(
    static_brushes: &[BrushVolume],
    movers: &[MapKinematicMover],
    is_see_through: impl Fn(&BrushVolume) -> bool,
) -> Vec<DoorGaps> {
    let is_solid = |brush: &&BrushVolume| !is_see_through(brush);
    let fixed: Vec<&BrushVolume> = static_brushes.iter().filter(is_solid).collect();
    movers
        .iter()
        .enumerate()
        .filter_map(|(mover_index, mover)| {
            if mover.brush_volumes.iter().any(&is_see_through) {
                return None;
            }
            let first_leg = first_leg(mover)?;
            let others = movers
                .iter()
                .enumerate()
                .filter(|&(index, _)| index != mover_index)
                .flat_map(|(_, other)| &other.brush_volumes)
                .filter(is_solid);
            let gaps = gaps(&mover.brush_volumes, first_leg, &fixed, others)?;
            Some(DoorGaps { mover_index, gaps })
        })
        .collect()
}

/// From a mover's first waypoint to its second, or `None` when it has only
/// one.
fn first_leg(mover: &MapKinematicMover) -> Option<DVec3> {
    let [start, next, ..] = mover.nodes.as_slice() else {
        return None;
    };
    Some(next.origin - start.origin)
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
    first_leg: DVec3,
    static_brushes: &[&'a BrushVolume],
    other_movers: impl Iterator<Item = &'a BrushVolume>,
) -> Option<Vec<Gap>> {
    let UprightBox { frame, thin, broad } = UprightBox::around(mover)?;

    let mut reach = Aabb::empty();
    for brush in mover {
        reach.expand_aabb(&brush.aabb);
    }
    let margin = DVec3::splat(BOUND_REACH_M + LOOK_PAST_M + frame.extents[broad]);
    let (reach_min, reach_max) = (reach.min - margin, reach.max + margin);
    let is_near = |brush: &&BrushVolume| {
        brush.aabb.min.cmple(reach_max).all() && brush.aabb.max.cmpge(reach_min).all()
    };
    let fixed: Vec<&BrushVolume> = static_brushes.iter().copied().filter(is_near).collect();
    let mut all = fixed.clone();
    all.extend(other_movers.filter(is_near));

    // A square footprint has no thinner axis: look across its slide first.
    let is_square = frame.extents[broad] - frame.extents[thin] <= SAME_WIDTH_M;
    let slides_along = |axis: usize| first_leg.dot(frame.axes[axis]);
    let [thin, broad] = if is_square && slides_along(thin).abs() > slides_along(broad).abs() {
        [broad, thin]
    } else {
        [thin, broad]
    };

    // Through the thinner axis, unless static solid covers the door's whole
    // face there, as jambs do for a door deeper than it is wide. Another
    // mover across the face is a second door in the same doorway.
    let bound_by = |axis: usize| [frame.extents[axis] * 0.5 + BOUND_REACH_M; 2];
    let view = |[through, across]: [usize; 2], solids: &[&BrushVolume]| {
        View::new(&frame, [through, across], bound_by(through), mover, solids)
    };
    let across_face = view([thin, broad], &fixed);
    if !across_face.is_covered(across_face.face) {
        let found = view([thin, broad], &all).gaps();
        if found.is_some() || !is_square {
            return found;
        }
        let other_face = view([broad, thin], &fixed);
        if other_face.is_covered(other_face.face) {
            return None;
        }
        return view([broad, thin], &all).gaps();
    }

    // A door drawn aside slides along this axis out of a pocket, whose end
    // can stand further off than a doorway's bounds do. A pocket's sides run
    // on past the door; a doorway's jambs give on to a room.
    let mut reach = bound_by(broad);
    let slides = slides_along(broad);
    if slides.abs() >= frame.extents[broad] * 0.5 {
        let mut behind = across_face.face;
        if slides > 0.0 {
            behind.max.x = behind.min.x;
            behind.min.x -= LOOK_PAST_M;
        } else {
            behind.min.x = behind.max.x;
            behind.max.x += LOOK_PAST_M;
        }
        if across_face.is_covered(behind) {
            reach[usize::from(slides < 0.0)] += frame.extents[broad];
        }
    }
    View::new(&frame, [broad, thin], reach, mover, &all).gaps()
}

/// The smallest box around a mover that stands on a horizontal base and
/// lines up with one of the mover's upright sides, whatever the outline of
/// its face or its plan. A box fitted to every side would lean with a leaf
/// cut on the slant.
struct UprightBox {
    frame: BrushFrame,
    /// Its horizontal axes, the shorter first.
    thin: usize,
    broad: usize,
}

impl UprightBox {
    /// `None` for a mover none of whose upright sides faces more along its
    /// thinner axis than across it, such as a leaning slab: it fills no
    /// upright doorway.
    fn around(mover: &[BrushVolume]) -> Option<Self> {
        let corners: Vec<DVec3> = mover
            .iter()
            .flat_map(|brush| brush_polytope(brush).vertices().collect::<Vec<_>>())
            .collect();
        if corners.is_empty() {
            return None;
        }
        let upright_sides: Vec<DVec3> = mover
            .iter()
            .flat_map(|brush| &brush.planes)
            .map(|side| side.normal.normalize())
            .filter(|normal| normal.y.abs() <= UPRIGHT_SLOPE)
            .map(|normal| canonical_direction(DVec3::new(normal.x, 0.0, normal.z).normalize()))
            .collect();
        let floor_area = |frame: &BrushFrame| frame.extents[0] * frame.extents[2];
        let frame = upright_sides
            .iter()
            .map(|&side| {
                let across = canonical_direction(side.cross(DVec3::Y));
                BrushFrame::fit([side, DVec3::Y, across], &corners)
            })
            .min_by(|a, b| {
                floor_area(a)
                    .total_cmp(&floor_area(b))
                    .then_with(|| axis_order(a.axes[0], b.axes[0]))
            })?;
        let (thin, broad) = if frame.extents[2] < frame.extents[0] {
            (2, 0)
        } else {
            (0, 2)
        };
        upright_sides
            .iter()
            .any(|side| side.dot(frame.axes[thin]).abs() > std::f64::consts::FRAC_1_SQRT_2)
            .then_some(Self { frame, thin, broad })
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
    /// The view along the first of two horizontal axes of `frame`, the other
    /// across it. Solid bounds the door up to `reach` behind and ahead of
    /// its middle.
    fn new(
        frame: &BrushFrame,
        [through, across]: [usize; 2],
        [behind, ahead]: [f64; 2],
        mover: &[BrushVolume],
        near: &[&BrushVolume],
    ) -> Self {
        let through_axis = frame.axes[through];
        let plane = [frame.axes[across], DVec3::Y];
        let flat = |p: DVec3| DVec2::new(p.dot(plane[0]), p.dot(plane[1]));
        let depth = frame.center.dot(through_axis);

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
                .clip(through_axis, depth + ahead)
                .1
                .clip(-through_axis, behind - depth)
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

    /// True when what bounds the door covers all of `rect`, which reaches no
    /// further than [`LOOK_PAST_M`] past the face.
    fn is_covered(&self, rect: Rect) -> bool {
        let bounds: Vec<Outline> = self
            .outlines
            .iter()
            .filter(|outline| outline.owner == Owner::Bound)
            .cloned()
            .collect();
        visit_uncovered(&bounds, rect, |_| ControlFlow::Break(())).is_continue()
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
                .min_by(|&a, &b| crossings[a].length().total_cmp(&crossings[b].length()))
        };
        let at_edge =
            shortest(|c| c.ends.contains(&End::Solid(Owner::Mover)) && c.ends[0] != c.ends[1]);
        let own = shortest(|c| c.ends == [End::Solid(Owner::Mover); 2]);
        let elsewhere = shortest(|c| c.ends == [End::Solid(Owner::Bound); 2]);

        if let Some(own) = own
            && at_edge.is_none_or(|edge| crossings[own].length() < crossings[edge].length())
        {
            return Patch::NeverWarns;
        }
        let Some(axis) = at_edge else {
            return Patch::NotTheDoors;
        };
        let width_along = |axis: usize| crossings[axis].width(patch.size[1 - axis]);
        let width = width_along(axis);
        if width > NARROW_GAP_M {
            // A slit under or beside a neighbour, such as the other leaf's
            // gap, runs into the door's edge from the side.
            return match elsewhere {
                Some(slit) if width_along(slit) <= NARROW_GAP_M => Patch::NotTheDoors,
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
            let width = match units(gap.width_m / format.units_to_meters()) {
                // Kilometres out, parse noise alone parts two turned faces.
                hair if hair == "0" => "under 0.01".to_owned(),
                width => width,
            };
            let side = side_name(gap.toward, format);
            let at = engine_to_map_units(gap.at, format)
                .to_array()
                .map(units)
                .join(", ");
            format!("{width} {side} near ({at})")
        })
        .collect();
    format!(
        "[Compiler] Door gap: closed, kinematic_mover '{name}' leaves a narrow gap you can see \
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
