// Mover poses along the authored path and the brushes posed at each.
// Termini are the first and last poses; mid poses sit at even arc length
// and at geometry knots.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 12)

use std::collections::HashMap;

use glam::{DVec3, Vec3};

use super::placement::KnotCounts;
use super::segment::{segment_may_touch_box, segment_touches_brush};
use crate::map_data::{BrushVolume, MapKinematicMover, MapKinematicWaypoint};
pub(crate) use crate::mover_pose::PosedBrush;
use crate::mover_pose::{BROKEN_PATH_REASON, path_waypoints};
use crate::mover_probe_channel::enclosure_inset;
use crate::partition::Aabb;

/// One end of a mover's travel: its path's first or last waypoint. Ordered
/// first before last, the report's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Terminus {
    First,
    Last,
}

impl Terminus {
    pub(crate) const BOTH: [Terminus; 2] = [Terminus::First, Terminus::Last];
    /// A gate mask with both termini's bits: gated at both, so shared.
    pub(crate) const BOTH_BITS: u8 = Terminus::First.bit() | Terminus::Last.bit();

    pub(crate) const fn index(self) -> usize {
        self as usize
    }

    /// This terminus's bit in a texel's two-bit gate mask.
    pub(crate) const fn bit(self) -> u8 {
        1 << self.index()
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Terminus::First => "first",
            Terminus::Last => "last",
        }
    }
}

/// A mover parked at one pose. Its brushes are tested one by one, never as
/// their hull, so a hollow mover keeps its doorways open.
#[derive(Debug, Clone)]
pub(crate) struct Pose {
    /// What reports call the pose: a terminus's authored waypoint name, or a
    /// mid pose's path fraction (`t 0.40`), which has no waypoint.
    pub(crate) name: String,
    pub(crate) brushes: Vec<PosedBrush>,
    /// Union of the brushes' bounds; always valid for an analysed mover,
    /// since one with no bounded brush is not analysed.
    pub(crate) bounds: Aabb,
}

impl Pose {
    /// Whether the closed segment `start..=end` touches one of the posed
    /// brushes.
    pub(crate) fn segment_touches(&self, start: DVec3, end: DVec3) -> bool {
        segment_may_touch_box(start, end, &self.bounds)
            && self
                .brushes
                .iter()
                .any(|brush| segment_touches_brush(start, end, brush))
    }

    /// Whether `point` lies inside one posed brush by at least `inset`
    /// metres on every one of that brush's planes; an inset of 0 is the
    /// inside-brush rule, inside or on the surface with no band. The one
    /// half-space test behind the probe channel's posed solid
    /// (`mover_probe_channel::PosedSolid`) and geometry-knot placement.
    pub(crate) fn contains_by(&self, point: DVec3, inset: f64) -> bool {
        self.brushes
            .iter()
            .any(|brush| in_half_spaces(point, brush, inset))
    }

    /// Whether the pose encloses the probe at `probe`: inside one posed
    /// brush by the probe channel's enclosure inset
    /// ([`enclosure_inset`]), so every lifted gather ray starts in solid.
    /// Every bake read of enclosure and geometry-knot placement read this.
    pub(crate) fn encloses(&self, probe: Vec3) -> bool {
        self.contains_by(probe.as_dvec3(), enclosure_inset(probe))
    }

    /// Heap bytes the posed brushes and their planes hold.
    pub(crate) fn brush_heap_bytes(&self) -> u64 {
        let planes: usize = self
            .brushes
            .iter()
            .map(|brush| brush.planes.capacity() * size_of::<(DVec3, f64)>())
            .sum();
        (self.brushes.capacity() * size_of::<PosedBrush>() + planes) as u64
    }

    pub(super) fn new(name: &str, brushes: &[BrushVolume], offset: DVec3) -> Self {
        // A brush without bounds has no face, so it covers nothing.
        let brushes: Vec<PosedBrush> = brushes
            .iter()
            .filter(|brush| brush.aabb.is_valid())
            .map(|brush| PosedBrush::translated(brush, offset))
            .collect();
        let mut bounds = Aabb::empty();
        for brush in &brushes {
            bounds.expand_aabb(&brush.bounds);
        }
        Self {
            name: name.to_string(),
            brushes,
            bounds,
        }
    }
}

/// Whether `point` lies inside `brush` by at least `inset` on every plane:
/// at 0, inside or on its surface, with no band. Plane normals are unit, as
/// parse builds them, so `inset` is metres.
fn in_half_spaces(point: DVec3, brush: &PosedBrush, inset: f64) -> bool {
    brush
        .planes
        .iter()
        .all(|&(normal, distance)| normal.dot(point) - distance <= -inset)
}

/// A mover the gate and the probe channel pose, alone: every other mover is
/// absent, as in the bake.
#[derive(Debug, Clone)]
pub(crate) struct AnalysedMover {
    pub(crate) mover_id: u32,
    pub(crate) label: String,
    /// Every pose along the path, in path order, at least two: the first is
    /// the first terminus and the last the last. Termini only until
    /// [`MoverPoses::place_poses`] adds the mid poses.
    pub(crate) poses: Vec<Pose>,
    /// Each pose's travel fraction t, the runtime's arc-length fraction
    /// ([`super::placement`]): 0 first, 1 last, strictly ascending.
    pub(crate) knots: Vec<f32>,
    /// How many of the knots are even poses and how many geometry knots.
    pub(crate) knot_counts: KnotCounts,
    /// Union of the posed brush bounds at every waypoint on the path, not
    /// only the termini.
    pub(crate) swept: Aabb,
    /// Per (bounded brush, path segment), the hull of the brush's bounds
    /// posed at the segment's two ends: a translated convex brush stays
    /// inside it along the segment. The probe channel's near-field domain
    /// widens these (`mover_probe_channel::NearFieldDomain`).
    pub(crate) brush_sweeps: Vec<Aabb>,
    /// The path's waypoint origins, in path order.
    pub(crate) path: Vec<DVec3>,
}

impl AnalysedMover {
    pub(crate) fn pose(&self, terminus: Terminus) -> &Pose {
        match terminus {
            Terminus::First => &self.poses[0],
            Terminus::Last => &self.poses[self.poses.len() - 1],
        }
    }
}

/// A mover the gate cannot pose at compile time, and why.
#[derive(Debug, Clone)]
pub(crate) struct NotAnalysedMover {
    pub(crate) mover_id: u32,
    pub(crate) label: String,
    pub(crate) reason: &'static str,
    /// What the side count reads: the bounds its brushes sweep over every
    /// waypoint at any rotation about the spin pivot; invalid for a broken
    /// path or a mover with no brush that blocks light, which gets no side
    /// count ([`MoverPoses::swept`]).
    pub(crate) swept: Aabb,
}

/// Every mover, analysed or not, each list ascending by `mover_id`.
#[derive(Debug, Clone, Default)]
pub(crate) struct MoverPoses {
    pub(crate) analysed: Vec<AnalysedMover>,
    pub(crate) not_analysed: Vec<NotAnalysedMover>,
}

pub(crate) const SPIN_REASON: &str =
    "spin axis set, so its parked rotation is unknowable at compile time";
pub(crate) const ONE_WAYPOINT_REASON: &str =
    "path holds one waypoint, so it has no second terminus";
pub(crate) const NO_BOUNDS_REASON: &str =
    "no brush has bounds, so it blocks no light at either terminus";
pub(crate) const SEE_THROUGH_REASON: &str =
    "every brush with bounds is see-through, so it blocks no light at either terminus";

impl MoverPoses {
    /// [`Self::resolve_blocking`] for movers whose every brush blocks light.
    #[cfg(test)]
    pub(crate) fn resolve(
        movers: &[MapKinematicMover],
        waypoints: &[MapKinematicWaypoint],
    ) -> Self {
        Self::resolve_blocking(movers, movers, waypoints)
    }

    /// Pose each mover at its path's first and last waypoint: its brushes that
    /// block light, which sit at the first waypoint, translated by
    /// (waypoint k − waypoint 0). A mover the gate cannot pose still keeps
    /// its swept bounds, so a spinner gets a side count.
    ///
    /// `blocking` is `authored` less its see-through brushes, mover for mover
    /// ([`SurfaceClasses::light_blocking_movers`]). Everything about a mover
    /// but its label comes from `blocking`, so a label is the same whatever
    /// class the mover's textures take.
    ///
    /// [`SurfaceClasses::light_blocking_movers`]:
    ///     crate::surface_classes::SurfaceClasses::light_blocking_movers
    pub(crate) fn resolve_blocking(
        authored: &[MapKinematicMover],
        blocking: &[MapKinematicMover],
        waypoints: &[MapKinematicWaypoint],
    ) -> Self {
        debug_assert_eq!(authored.len(), blocking.len());
        let by_name: HashMap<&str, &MapKinematicWaypoint> = waypoints
            .iter()
            .map(|waypoint| (waypoint.name.as_str(), waypoint))
            .collect();
        let mut poses = Self::default();
        for ((authored, mover), label) in authored.iter().zip(blocking).zip(mover_labels(authored))
        {
            // A spin axis admits scripted spin even at zero authored speed.
            let spins = mover.spin_axis != [0.0; 3];
            let path = path_waypoints(&mover.path, &by_name);
            let swept = path.as_ref().map_or_else(
                |_| Aabb::empty(),
                |path| swept_bounds(&mover.brush_volumes, path, spins),
            );
            // A mover with no bounded brush poses empty: it gates nothing,
            // and analysing it would only cost the probe channel two posed
            // bakes.
            let bounded = |mover: &MapKinematicMover| {
                mover
                    .brush_volumes
                    .iter()
                    .any(|brush| brush.aabb.is_valid())
            };
            let reason = match &path {
                _ if spins => Some(SPIN_REASON),
                Err(reason) => Some(*reason),
                Ok(path) if path.len() < 2 => Some(ONE_WAYPOINT_REASON),
                Ok(_) if !bounded(authored) => Some(NO_BOUNDS_REASON),
                Ok(_) if !bounded(mover) => Some(SEE_THROUGH_REASON),
                Ok(_) => None,
            };
            let (Ok(path), None) = (path, reason) else {
                poses.not_analysed.push(NotAnalysedMover {
                    mover_id: mover.mover_id,
                    label,
                    reason: reason.unwrap_or(BROKEN_PATH_REASON),
                    swept,
                });
                continue;
            };
            let (first, last) = (path[0], path[path.len() - 1]);
            poses.analysed.push(AnalysedMover {
                mover_id: mover.mover_id,
                label,
                poses: vec![
                    Pose::new(&first.name, &mover.brush_volumes, DVec3::ZERO),
                    Pose::new(&last.name, &mover.brush_volumes, last.origin - first.origin),
                ],
                knots: vec![0.0, 1.0],
                knot_counts: KnotCounts::TERMINI,
                swept,
                brush_sweeps: brush_sweeps(&mover.brush_volumes, &path),
                path: path.iter().map(|waypoint| waypoint.origin).collect(),
            });
        }
        poses.analysed.sort_by_key(|mover| mover.mover_id);
        poses.not_analysed.sort_by_key(|mover| mover.mover_id);
        poses
    }

    pub(crate) fn mover(&self, mover_id: u32) -> Option<&AnalysedMover> {
        self.analysed
            .binary_search_by_key(&mover_id, |mover| mover.mover_id)
            .ok()
            .map(|at| &self.analysed[at])
    }

    /// Mover `mover_id`'s label, analysed or not.
    pub(crate) fn label(&self, mover_id: u32) -> Option<&str> {
        self.mover(mover_id)
            .map(|mover| mover.label.as_str())
            .or_else(|| {
                self.not_analysed
                    .iter()
                    .find(|mover| mover.mover_id == mover_id)
                    .map(|mover| mover.label.as_str())
            })
    }

    /// The movers the side count covers, with their swept bounds, ascending
    /// by `mover_id`: each mover, analysed or not, whose path and brushes
    /// give it bounds. One without bounds covers nothing, so it gates no
    /// texel and gets no side count.
    pub(crate) fn swept(&self) -> Vec<(u32, &Aabb)> {
        let analysed = self
            .analysed
            .iter()
            .map(|mover| (mover.mover_id, &mover.swept));
        let not_analysed = self
            .not_analysed
            .iter()
            .map(|mover| (mover.mover_id, &mover.swept));
        let mut swept: Vec<(u32, &Aabb)> = analysed
            .chain(not_analysed)
            .filter(|(_, swept)| swept.is_valid())
            .collect();
        swept.sort_by_key(|(mover_id, _)| *mover_id);
        swept
    }
}

/// The bounds `brushes` sweep over every waypoint of `path`, translated by
/// (waypoint − first waypoint); invalid when no brush has bounds.
///
/// A mover that `spins` may park at any rotation, so each waypoint
/// contributes the box around the sphere its brushes sweep about the spin
/// pivot. The pivot is the mover's origin, the first waypoint, where its
/// geometry's local frame is rooted; the radius is the farthest brush-bounds
/// corner from it, which encloses every brush at every rotation.
fn swept_bounds(brushes: &[BrushVolume], path: &[&MapKinematicWaypoint], spins: bool) -> Aabb {
    let Some(first) = path.first() else {
        return Aabb::empty();
    };
    let mut authored = Aabb::empty();
    for brush in brushes.iter().filter(|brush| brush.aabb.is_valid()) {
        authored.expand_aabb(&brush.aabb);
    }
    if !authored.is_valid() {
        return authored;
    }
    let pivot = first.origin;
    if spins {
        let radius = brushes
            .iter()
            .filter(|brush| brush.aabb.is_valid())
            .flat_map(|brush| {
                let (min, max) = (brush.aabb.min, brush.aabb.max);
                (0..8).map(move |corner: u32| {
                    DVec3::new(
                        if corner & 1 == 0 { min.x } else { max.x },
                        if corner & 2 == 0 { min.y } else { max.y },
                        if corner & 4 == 0 { min.z } else { max.z },
                    )
                })
            })
            .map(|corner| corner.distance(pivot))
            .fold(0.0_f64, f64::max);
        authored = Aabb {
            min: pivot - DVec3::splat(radius),
            max: pivot + DVec3::splat(radius),
        };
    }
    let mut swept = Aabb::empty();
    for waypoint in path {
        let offset = waypoint.origin - pivot;
        swept.expand_aabb(&Aabb {
            min: authored.min + offset,
            max: authored.max + offset,
        });
    }
    swept
}

/// Per (bounded brush, path segment), the hull of the brush's bounds posed
/// at both segment ends ([`AnalysedMover::brush_sweeps`]). A path with no
/// segment sweeps nothing past the first pose, so each brush gets its own
/// bounds there.
fn brush_sweeps(brushes: &[BrushVolume], path: &[&MapKinematicWaypoint]) -> Vec<Aabb> {
    let Some(first) = path.first() else {
        return Vec::new();
    };
    let offsets: Vec<DVec3> = path.iter().map(|wp| wp.origin - first.origin).collect();
    let mut sweeps = Vec::new();
    for brush in brushes.iter().filter(|brush| brush.aabb.is_valid()) {
        let posed = |offset: DVec3| Aabb {
            min: brush.aabb.min + offset,
            max: brush.aabb.max + offset,
        };
        if offsets.len() < 2 {
            sweeps.push(posed(DVec3::ZERO));
            continue;
        }
        for ends in offsets.windows(2) {
            let mut hull = posed(ends[0]);
            hull.expand_aabb(&posed(ends[1]));
            sweeps.push(hull);
        }
    }
    sweeps
}

/// What reports and warnings call each mover, in `movers`' order.
pub(crate) fn mover_labels(movers: &[MapKinematicMover]) -> Vec<String> {
    let base_labels: Vec<String> = movers.iter().map(base_label).collect();
    let mut label_uses: HashMap<&str, usize> = HashMap::new();
    for label in &base_labels {
        *label_uses.entry(label.as_str()).or_default() += 1;
    }
    movers
        .iter()
        .zip(&base_labels)
        .map(|(mover, base)| {
            // Two movers sharing a name, or unnamed ones sharing a centre,
            // are told apart by id.
            if label_uses[base.as_str()] > 1 {
                format!("{base} (id {})", mover.mover_id)
            } else {
                base.clone()
            }
        })
        .collect()
}

/// The mover's name, or for an unnamed mover the centre of its authored
/// brushes' bounds. [`mover_labels`] appends the id when another mover's label
/// is the same.
fn base_label(mover: &MapKinematicMover) -> String {
    let name = mover.name.trim();
    if !name.is_empty() {
        return format!("kinematic_mover '{name}'");
    }
    let mut bounds = Aabb::empty();
    for brush in mover.brush_volumes.iter().filter(|b| b.aabb.is_valid()) {
        bounds.expand_aabb(&brush.aabb);
    }
    let centre = if bounds.is_valid() {
        bounds.centroid()
    } else {
        mover.origin
    };
    format!(
        "kinematic_mover at ({:.3}, {:.3}, {:.3}) m",
        centre.x, centre.y, centre.z
    )
}
