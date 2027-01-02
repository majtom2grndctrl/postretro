//! What a group or a brush entity holds, found by where it stands.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::HashMap;

use glam::{DMat3, DVec3, Vec3Swizzles};

use super::STILL;
use crate::map::document::Face;
use crate::map::edit::facing::{ANGLE, ANGLES, MANGLE};
use crate::map::index::Index;
use crate::map::merge_brushes::linked::{BrushFaces, Motion};
use crate::map::query::diff::content::keys_text;
use crate::map::three_way::contents::{hashed, sorted_textures};
use crate::map::view::{ObjectId, View};

/// On where a part stands: what TrenchBroom rounds at a motion.
pub(super) const STANDS: f64 = 0.05;

/// How long each side of a cell is that parts are found by.
const CELL: f64 = 8.0;

/// One thing a container holds.
pub(in crate::map::three_way) struct Part<'d> {
    /// What it is of: itself, or the brush entity that owns the brush.
    pub(super) object: ObjectId,
    /// The mean of a brush's corners, which a motion carries, or an origin.
    pub(super) centre: DVec3,
    low: DVec3,
    high: DVec3,
    /// What a motion leaves of it: a brush's textures, or an entity's class
    /// and its keys, but for those that place it.
    pub(super) kind: u64,
    pub(super) what: What<'d>,
}

pub(super) enum What<'d> {
    Brush {
        faces: BrushFaces<'d>,
        /// The three points each face line states.
        points: Vec<[DVec3; 3]>,
    },
    Point {
        class: &'d str,
    },
}

impl<'d> Part<'d> {
    fn of_brush(view: &View<'d>, brush: usize, object: ObjectId) -> Option<Self> {
        let held = &view.brushes[brush];
        let (entity, at) = held.source;
        let brush = &view.document.entities[entity].brushes[at];
        let corners = held.hull?;
        let (sum, count) = corners
            .vertices()
            .fold((DVec3::ZERO, 0.0), |(sum, count), corner| {
                (sum + corner, count + 1.0)
            });
        let points = |face: &Face| face.points;
        Some(Self {
            object,
            centre: sum / count,
            low: held.bounds.min,
            high: held.bounds.max,
            kind: hashed(sorted_textures(&brush.faces)),
            what: What::Brush {
                faces: BrushFaces::read(brush)?,
                points: brush.faces.iter().map(points).collect(),
            },
        })
    }

    pub(super) fn is_brush(&self) -> bool {
        matches!(self.what, What::Brush { .. })
    }

    pub(super) fn faces(&self) -> Option<&BrushFaces<'d>> {
        match &self.what {
            What::Brush { faces, .. } => Some(faces),
            What::Point { .. } => None,
        }
    }

    pub(super) fn size(&self) -> DVec3 {
        self.high - self.low
    }

    /// Its lengths, whichever way it lies, to find it by.
    pub(super) fn lengths(&self) -> [i64; 3] {
        let lengths = (self.size() * 8.0).round().to_array();
        let mut lengths = lengths.map(|length| length as i64);
        lengths.sort_unstable();
        lengths
    }

    /// Whether `self` could be `other` moved.
    fn is_like(&self, other: &Self) -> bool {
        self.kind == other.kind && self.is_brush() == other.is_brush()
    }

    /// Whether `motion` takes `self` onto `other`.
    pub(super) fn lands(&self, motion: &Motion, other: &Self) -> bool {
        self.is_like(other)
            && self.comes_to(motion, other)
            && match (self.faces(), other.faces()) {
                (Some(a), Some(b)) => motion.carries_brush(a, b),
                _ => true,
            }
    }

    fn comes_to(&self, motion: &Motion, other: &Self) -> bool {
        let at = motion.point(self.centre);
        at.abs_diff_eq(other.centre, STANDS)
    }

    /// Whether `motion` takes `self` onto `other` but for what it wears: a
    /// brush of that size in other textures, or an entity of that class with
    /// other keys.
    pub(super) fn covers(&self, motion: &Motion, other: &Self) -> bool {
        self.comes_to(motion, other)
            && match (&self.what, &other.what) {
                (What::Brush { .. }, What::Brush { .. }) => {
                    let turned = motion.rotation * DMat3::from_diagonal(self.size());
                    let turned = turned.x_axis.abs() + turned.y_axis.abs() + turned.z_axis.abs();
                    turned.abs_diff_eq(other.size(), 2.0 * STANDS)
                }
                (What::Point { class: a }, What::Point { class: b }) => a == b,
                _ => false,
            }
    }

    /// Whether most faces of `self` stay, and a corner with them, as `motion`
    /// takes it to `other`, in the same textures: a push of a face leaves it
    /// so.
    pub(super) fn is_pushed_to(&self, motion: &Motion, other: &Self) -> bool {
        let (Some(a), Some(b)) = (self.faces(), other.faces()) else {
            return false;
        };
        if !self.is_like(other) {
            return false;
        }
        let held = a.planes.iter().filter_map(|plane| {
            let normal = motion.rotation * plane.normal;
            let distance = plane.distance + normal.dot(motion.translation);
            let mut planes = b.planes.iter();
            let is_there = planes.any(|held| {
                held.normal.abs_diff_eq(normal, 1e-5) && (held.distance - distance).abs() <= STANDS
            });
            is_there.then_some(normal)
        });
        let held: Vec<DVec3> = held.collect();
        let is_most = 2 * held.len() > a.planes.len();
        // Three that span space meet in a corner.
        let mut span: Vec<DVec3> = Vec::new();
        for normal in held {
            let is_new = match span.as_slice() {
                [] => true,
                [first] => first.cross(normal).length() > 0.05,
                [first, second, ..] => first.cross(*second).dot(normal).abs() > 0.05,
            };
            if is_new {
                span.push(normal);
            }
        }
        is_most && span.len() >= 3
    }

    /// Whether `motion` takes the points that the face lines of `self` state
    /// onto those of `other`: an editor that turns a brush carries them too.
    pub(super) fn is_traced(&self, motion: &Motion, other: &Self) -> bool {
        self.is_brush() && self.lines_to(motion, other) == self.lines()
    }

    /// The same of most of them: an edit of the brush leaves the others.
    pub(super) fn is_mostly_traced(&self, motion: &Motion, other: &Self) -> bool {
        2 * self.lines_to(motion, other) > self.lines()
    }

    /// The motion with that rotation that takes most face lines of `self` onto
    /// those of `other`, as a push of the faces between leaves them.
    pub(super) fn turned_to(&self, rotation: DMat3, other: &Self) -> Option<Motion> {
        let (What::Brush { points: a, .. }, What::Brush { points: b, .. }) =
            (&self.what, &other.what)
        else {
            return None;
        };
        let shifts = a.iter().flat_map(|from| {
            let from = rotation * from[0];
            b.iter().map(move |to| to[0] - from)
        });
        shifts
            .map(|translation| Motion {
                rotation,
                translation,
            })
            .find(|motion| self.is_mostly_traced(motion, other))
    }

    fn lines(&self) -> usize {
        match &self.what {
            What::Brush { points, .. } => points.len(),
            What::Point { .. } => 0,
        }
    }

    /// How many of its face lines `motion` takes onto one of `other`.
    pub(super) fn lines_to(&self, motion: &Motion, other: &Self) -> usize {
        let (What::Brush { points: a, .. }, What::Brush { points: b, .. }) =
            (&self.what, &other.what)
        else {
            return 0;
        };
        let taken = a.iter().filter(|points| {
            let moved = points.map(|point| motion.point(point));
            // A mirrored face states the last two the other way round.
            let moved = match motion.mirrors() {
                true => [moved[0], moved[2], moved[1]],
                false => moved,
            };
            b.iter().any(|held| {
                let mut pairs = held.iter().zip(&moved);
                pairs.all(|(held, moved)| held.abs_diff_eq(*moved, STANDS))
            })
        });
        taken.count()
    }
}

/// What a container holds.
pub(in crate::map::three_way) struct Parts<'d> {
    parts: Vec<Part<'d>>,
    /// The parts whose centres each cell holds.
    cells: HashMap<[i64; 3], Vec<usize>>,
    /// How many there are of each kind.
    kinds: HashMap<u64, usize>,
}

impl<'d> Parts<'d> {
    /// The parts `objects` are: entities without brushes, and brushes, those
    /// of the brush entities among them.
    pub(in crate::map::three_way) fn of(index: &Index<'d>, objects: &[ObjectId]) -> Self {
        let view = &index.view;
        let mut parts = Vec::new();
        for &object in objects {
            match object {
                ObjectId::Brush(brush) => parts.extend(Part::of_brush(view, brush, object)),
                ObjectId::Entity(entity) => match view.entities[entity].origin {
                    Some(origin) => parts.push(Part {
                        object,
                        centre: origin,
                        low: origin,
                        high: origin,
                        kind: hashed(keys_text(index, entity, &["origin", ANGLE, ANGLES, MANGLE])),
                        what: What::Point {
                            class: view.entity(entity).classname(),
                        },
                    }),
                    None => {
                        let held = view.entities[entity].brushes.clone();
                        parts.extend(held.filter_map(|brush| Part::of_brush(view, brush, object)));
                    }
                },
                _ => {}
            }
        }
        let mut cells: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
        let mut kinds: HashMap<u64, usize> = HashMap::new();
        for (at, part) in parts.iter().enumerate() {
            cells.entry(cell(part.centre)).or_default().push(at);
            *kinds.entry(part.kind).or_default() += 1;
        }
        Self {
            parts,
            cells,
            kinds,
        }
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &Part<'d>> {
        self.parts.iter()
    }

    pub(super) fn at(&self, at: usize) -> &Part<'d> {
        &self.parts[at]
    }

    pub(super) fn count(&self) -> usize {
        self.parts.len()
    }

    pub(super) fn has_brushes(&self) -> bool {
        self.all().any(Part::is_brush)
    }

    /// Whether more than half of what each holds has its like in the other, of
    /// one kind and size.
    pub(in crate::map::three_way) fn is_mostly_like(&self, other: &Self) -> bool {
        let mut left: HashMap<(u64, [i64; 3]), usize> = HashMap::new();
        for part in &other.parts {
            *left.entry((part.kind, part.lengths())).or_default() += 1;
        }
        let like = self.parts.iter().filter(|part| {
            let left = left.get_mut(&(part.kind, part.lengths()));
            left.filter(|left| **left > 0)
                .map(|left| *left -= 1)
                .is_some()
        });
        2 * like.count() > self.parts.len().max(other.parts.len())
    }

    /// How many it holds of the kind of `part`.
    pub(super) fn like(&self, part: &Part<'_>) -> usize {
        self.kinds.get(&part.kind).copied().unwrap_or_default()
    }

    /// The parts that stand about `point`.
    pub(super) fn near(&self, point: DVec3) -> impl Iterator<Item = usize> + '_ {
        let (low, high) = (cell(point - STANDS), cell(point + STANDS));
        let cells = (low[0]..=high[0]).flat_map(move |x| {
            (low[1]..=high[1]).flat_map(move |y| (low[2]..=high[2]).map(move |z| [x, y, z]))
        });
        cells.flat_map(|at| self.cells.get(&at).into_iter().flatten().copied())
    }

    /// Whether `motion` takes `part` onto one just like it here.
    pub(super) fn holds(&self, part: &Part<'_>, motion: &Motion) -> bool {
        self.near(motion.point(part.centre))
            .any(|at| part.lands(motion, &self.parts[at]))
    }

    /// Whether `motion` takes a part of `self` onto one just like it in `other`.
    pub(in crate::map::three_way) fn takes_some(&self, other: &Self, motion: &Motion) -> bool {
        self.all().any(|part| other.holds(part, motion))
    }

    /// Whether each part stands in `other` as it does here.
    pub(in crate::map::three_way) fn all_stand_in(&self, other: &Self) -> bool {
        self.count() > 0 && self.all().all(|part| other.holds(part, &STILL))
    }

    /// Whether it takes the lines of `part` along too.
    pub(super) fn traces(&self, part: &Part<'_>, motion: &Motion) -> bool {
        self.near(motion.point(part.centre)).any(|at| {
            let held = &self.parts[at];
            part.lands(motion, held) && part.is_traced(motion, held)
        })
    }

    /// Whether something stands where `motion` takes a part of `self`,
    /// whatever it is.
    pub(super) fn lands_on(&self, other: &Self, motion: &Motion) -> bool {
        self.parts.iter().any(|part| {
            let mut near = other.near(motion.point(part.centre));
            near.any(|at| part.comes_to(motion, &other.parts[at]))
        })
    }

    /// Whether, along each axis, the space one fills lies within the other's,
    /// as where a face was pushed. A turn about the middle leaves it so too,
    /// and changes two of its lengths for each other.
    pub(super) fn nests(&self, other: &Self) -> bool {
        let ((low, high), (their_low, their_high)) = (self.span(), other.span());
        let (up, down) = (their_low - low, high - their_high);
        let within = up.cmpge(DVec3::splat(-STANDS)) & down.cmpge(DVec3::splat(-STANDS));
        let around = up.cmple(DVec3::splat(STANDS)) & down.cmple(DVec3::splat(STANDS));
        let (size, their) = (high - low, their_high - their_low);
        let turned = [DVec3::new(size.y, size.x, size.z), size.zyx(), size.xzy()];
        let is_turned = !size.abs_diff_eq(their, 2.0 * STANDS)
            && turned
                .iter()
                .any(|size| size.abs_diff_eq(their, 2.0 * STANDS));
        (within | around).all() && !is_turned
    }

    pub(super) fn span(&self) -> (DVec3, DVec3) {
        self.parts.iter().fold(
            (DVec3::INFINITY, DVec3::NEG_INFINITY),
            |(low, high), part| (low.min(part.low), high.max(part.high)),
        )
    }
}

fn cell(point: DVec3) -> [i64; 3] {
    (point / CELL).floor().to_array().map(|at| at as i64)
}
