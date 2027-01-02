//! Linked-group instances: proof that they are rigid copies of each other,
//! brush for brush, before and after a merge, and the rigid [`Motion`] that
//! carries one onto another.
//!
//! See: context/lib/build_pipeline.md §Map editing

use glam::{DMat3, DMat4, DVec3};

use crate::map::document::{Brush, Document, Entity};
use crate::map::geometry::{ON_PLANE_EPSILON, Plane};
use crate::map::scope::LinkSet;

/// Slack on a transformed unit normal, per component.
const NORMAL_EPSILON: f64 = 1e-6;

/// Slack on a face's stated point, per component. TrenchBroom moves the three
/// points a face states and snaps each by up to 0.001; the slack is twice
/// that, since turns add up. Points close together make the plane they state
/// drift far past the slack on a plane.
const STATED_EPSILON: f64 = 0.002;

/// For one instance: per member entity, per brush, the face of this
/// instance that is each face of the first instance's brush, in that
/// brush's face order.
pub(crate) type FaceOrder = Vec<Vec<Vec<usize>>>;

/// Proof that one instance is a copy of the first: the motion that carries
/// it there, and which of its faces is which face of the first.
pub(crate) struct Match {
    pub(crate) motion: Motion,
    pub(crate) order: FaceOrder,
}

/// The proof for every instance of `set`, or `None` unless each instance is
/// the first one under a rotation or mirror plus a translation: entity for
/// entity and brush for brush in file order, every face on the moved plane
/// or the moved points of a face with the same texture.
///
/// Merging the same brushes at the same faces in every instance then keeps
/// the instances copies of each other, which is what TrenchBroom needs to
/// keep them linked. Faces may be listed in another order per instance:
/// TrenchBroom keeps the order, but a generator that writes instances may
/// not, and the editor compares brushes, not face order.
pub(crate) fn match_instances(document: &Document, set: &LinkSet) -> Option<Vec<Match>> {
    match_instances_where(document, set, |_, _| true)
}

/// [`match_instances`], taking for each instance only a motion `accept`
/// also takes, given the instance's place in `set` and the motion.
pub(crate) fn match_instances_where(
    document: &Document,
    set: &LinkSet,
    accept: impl Fn(usize, &Motion) -> bool,
) -> Option<Vec<Match>> {
    let first = set.instances.first()?;
    let reference = Instance::read(document, first)?;
    set.instances
        .iter()
        .enumerate()
        .map(|(place, members)| {
            let copy = Instance::read(document, members)?;
            if copy.layout() != reference.layout() {
                return None;
            }
            // The editor's recorded placement is only a hint, and a solved
            // motion only a guess from one brush: either must then carry
            // every plane of the copy onto the reference.
            recorded_motion(&reference, &copy)
                .into_iter()
                .chain(solved_motions(&reference, &copy))
                .find_map(|motion| {
                    if !accept(place, &motion) {
                        return None;
                    }
                    let order = motion.face_order(&reference, &copy)?;
                    Some(Match { motion, order })
                })
        })
        .collect()
}

/// Whether the instances of `set`, as `document` now holds them, are still
/// the copies `matches` proved: each under the motion proved for it, its
/// faces corresponding as `orders` says they now do. A merge moves no plane,
/// so the motion stands; it only drops and reorders face lines, which is
/// why the correspondence is handed in rather than solved again.
pub(crate) fn still_match(
    document: &Document,
    set: &LinkSet,
    matches: &[Match],
    orders: &[FaceOrder],
) -> bool {
    let Some(reference) = set
        .instances
        .first()
        .and_then(|first| Instance::read(document, first))
    else {
        return false;
    };
    set.instances.len() == matches.len()
        && matches.len() == orders.len()
        && set
            .instances
            .iter()
            .zip(matches)
            .zip(orders)
            .all(|((members, proof), order)| {
                Instance::read(document, members)
                    .is_some_and(|copy| proof.motion.follows(&reference, &copy, order))
            })
}

/// Whether `group`'s recorded placement scales or shears.
pub(crate) fn placed_out_of_shape(group: &Entity) -> bool {
    group
        .property("_tb_transformation")
        .and_then(parse_placement)
        .is_some_and(|placement| Motion::placed(&placement).is_none())
}

/// Whether `copy` is `reference` scaled or sheared, as the placements
/// TrenchBroom records say: they carry every point the copy's faces state
/// onto the plane of a face of the reference with the same texture. Both are
/// an instance's members, as in [`LinkSet::instances`]. With no brush to
/// test, the placements' word stands.
pub(crate) fn is_scaled_copy(document: &Document, reference: &[usize], copy: &[usize]) -> bool {
    let (Some(reference), Some(copy)) = (
        Instance::read(document, reference),
        Instance::read(document, copy),
    ) else {
        return false;
    };
    let (Some(to), Some(from)) = (reference.placement, copy.placement) else {
        return false;
    };
    let between = to * from.inverse();
    if copy.layout() != reference.layout()
        || !between.is_finite()
        || !is_affine(&between)
        || Motion::placed(&between).is_some()
    {
        return false;
    }
    let slack = STATED_EPSILON
        * DMat3::from_mat4(between)
            .to_cols_array()
            .map(f64::abs)
            .iter()
            .sum::<f64>()
            .max(1.0);
    let carries = |from: &BrushFaces, face: usize, to: &BrushFaces, onto: usize| {
        from.textures[face] == to.textures[onto]
            && from.stated[face].iter().all(|&point| {
                to.planes[onto]
                    .offset(between.transform_point3(point))
                    .abs()
                    <= slack
            })
    };
    let brushes = |instance: &Instance<'_>| instance.brushes.iter().flatten().count();
    let mut pairs = reference
        .brushes
        .iter()
        .flatten()
        .zip(copy.brushes.iter().flatten());
    brushes(&reference) == brushes(&copy)
        && pairs.all(|(to, from)| {
            pair_faces(to.planes.len(), from.planes.len(), |onto, face| {
                carries(from, face, to, onto)
            })
            .is_some()
        })
}

fn is_affine(placement: &DMat4) -> bool {
    placement.row(3).abs_diff_eq(glam::DVec4::W, NORMAL_EPSILON)
}

/// For each of `expected` faces, a face among `held` that `carries` takes
/// onto it, none twice; `None` when some face finds none.
fn pair_faces(
    expected: usize,
    held: usize,
    carries: impl Fn(usize, usize) -> bool,
) -> Option<Vec<usize>> {
    let mut taken = vec![false; held];
    (0..expected)
        .map(|face| {
            let found = (0..held).find(|&from| !taken[from] && carries(face, from))?;
            taken[found] = true;
            Some(found)
        })
        .collect()
}

struct Instance<'a> {
    /// The group's `_tb_transformation`, when it has a usable one.
    placement: Option<DMat4>,
    /// Per member entity, per brush.
    brushes: Vec<Vec<BrushFaces<'a>>>,
}

/// A brush's faces as the proofs read them.
pub(crate) struct BrushFaces<'a> {
    pub(crate) planes: Vec<Plane>,
    /// The three points each face line states.
    stated: Vec<[DVec3; 3]>,
    textures: Vec<&'a str>,
}

impl<'a> Instance<'a> {
    fn read(document: &'a Document, members: &[usize]) -> Option<Self> {
        let root = &document.entities[*members.first()?];
        let placement = match root.property("_tb_transformation") {
            Some(text) => parse_placement(text),
            None => Some(DMat4::IDENTITY),
        };
        let brushes = members
            .iter()
            .map(|&member| {
                document.entities[member]
                    .brushes
                    .iter()
                    .map(BrushFaces::read)
                    .collect()
            })
            .collect::<Option<_>>()?;
        Some(Self { placement, brushes })
    }

    /// Face count per brush, per entity.
    fn layout(&self) -> Vec<Vec<usize>> {
        self.brushes
            .iter()
            .map(|entity| entity.iter().map(|brush| brush.planes.len()).collect())
            .collect()
    }
}

impl<'a> BrushFaces<'a> {
    /// `None` when a face line states no plane.
    pub(crate) fn read(brush: &'a Brush) -> Option<Self> {
        Some(Self {
            planes: brush
                .faces
                .iter()
                .map(|face| Plane::from_points(&face.points))
                .collect::<Option<_>>()?,
            stated: brush.faces.iter().map(|face| face.points).collect(),
            textures: brush
                .faces
                .iter()
                .map(|face| face.surface.texture.as_str())
                .collect(),
        })
    }
}

/// Sixteen numbers, row by row, with the translation in the fourth column.
pub(crate) fn parse_placement(text: &str) -> Option<DMat4> {
    let values: Vec<f64> = text
        .split_whitespace()
        .map(|token| token.parse().ok())
        .collect::<Option<_>>()?;
    let rows: [f64; 16] = values.try_into().ok()?;
    Some(DMat4::from_cols_array(&rows).transpose())
}

/// Whether `linear` takes each axis onto an axis, at whatever scale: where it
/// does not, corners on the grid land off it.
pub(crate) fn is_square(linear: &DMat3) -> bool {
    let axes = [linear.x_axis, linear.y_axis, linear.z_axis];
    axes.iter().all(|axis| {
        let longest = axis.abs().max_element();
        (axis.length() - longest).abs() <= 1e-9 * longest.max(1.0)
    })
}

/// `p → rotation * p + translation`, a rotation or mirror and a shift.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Motion {
    pub(crate) rotation: DMat3,
    pub(crate) translation: DVec3,
}

impl Motion {
    /// The motion that only shifts, by `delta`.
    pub(crate) fn shift(delta: DVec3) -> Self {
        Self {
            rotation: DMat3::IDENTITY,
            translation: delta,
        }
    }

    pub(crate) fn is_shift(&self) -> bool {
        self.rotation == DMat3::IDENTITY
    }

    /// Whether it leaves every point in place.
    pub(crate) fn is_still(&self) -> bool {
        self.is_shift() && self.translation == DVec3::ZERO
    }

    /// Whether it turns a clockwise winding counter-clockwise.
    pub(crate) fn mirrors(&self) -> bool {
        self.rotation.determinant() < 0.0
    }

    pub(crate) fn point(&self, point: DVec3) -> DVec3 {
        self.rotation * point + self.translation
    }

    pub(crate) fn inverse(&self) -> Self {
        let rotation = self.rotation.inverse();
        Self {
            rotation,
            translation: -(rotation * self.translation),
        }
    }

    /// `self` after `first`.
    pub(crate) fn after(&self, first: &Self) -> Self {
        Self {
            rotation: self.rotation * first.rotation,
            translation: self.point(first.translation),
        }
    }

    /// `self`, made in one frame, as it is in the frame `frame` carries that
    /// one onto. A shift stays exactly a shift.
    pub(crate) fn within(&self, frame: &Self) -> Self {
        if self.is_shift() {
            return Self::shift(frame.rotation * self.translation);
        }
        frame.after(self).after(&frame.inverse()).tidy()
    }

    /// The rotation with float noise below 1e-9 snapped off, so a quarter
    /// turn reads as exact.
    pub(crate) fn tidy(mut self) -> Self {
        let mut columns = self.rotation.to_cols_array();
        for value in &mut columns {
            let rounded = value.round();
            if (*value - rounded).abs() < 1e-9 {
                *value = rounded;
            }
        }
        self.rotation = DMat3::from_cols_array(&columns);
        self
    }

    /// `None` unless `rotation` is a rotation or mirror with no scale or
    /// shear.
    fn rigid(rotation: DMat3, translation: DVec3) -> Option<Self> {
        let drift = rotation.transpose() * rotation - DMat3::IDENTITY;
        let rigid = drift
            .to_cols_array()
            .iter()
            .all(|value| value.abs() <= NORMAL_EPSILON);
        (rigid && translation.is_finite()).then_some(Self {
            rotation,
            translation,
        })
    }

    /// The motion `placement` states, `None` where it scales or shears.
    pub(crate) fn placed(placement: &DMat4) -> Option<Self> {
        is_affine(placement)
            .then(|| Self::rigid(DMat3::from_mat4(*placement), placement.w_axis.truncate()))
            .flatten()
    }

    /// Whether face `from` of `copy` lands on face `to` of `reference`, with
    /// its texture: plane on plane, or the points it states on those the
    /// other states.
    pub(crate) fn carries(
        &self,
        copy: &BrushFaces,
        from: usize,
        reference: &BrushFaces,
        to: usize,
    ) -> bool {
        copy.textures[from] == reference.textures[to]
            && (self.carries_plane(&copy.planes[from], &reference.planes[to])
                || self.carries_stated(copy, from, reference, to))
    }

    fn carries_plane(&self, plane: &Plane, expected: &Plane) -> bool {
        let normal = self.rotation * plane.normal;
        // A plane's distance grows by `normal · translation`.
        let distance = plane.distance + expected.normal.dot(self.translation);
        (normal - expected.normal).abs().max_element() <= NORMAL_EPSILON
            && (distance - expected.distance).abs() <= ON_PLANE_EPSILON
    }

    /// In any order: a mirror restates a face's points to keep it facing out.
    fn carries_stated(
        &self,
        copy: &BrushFaces,
        from: usize,
        reference: &BrushFaces,
        to: usize,
    ) -> bool {
        const ORDERS: [[usize; 3]; 6] = [
            [0, 1, 2],
            [1, 2, 0],
            [2, 0, 1],
            [0, 2, 1],
            [2, 1, 0],
            [1, 0, 2],
        ];
        let normal = self.rotation * copy.planes[from].normal;
        let moved = copy.stated[from].map(|point| self.point(point));
        let expected = &reference.stated[to];
        normal.dot(reference.planes[to].normal) > 0.0
            && ORDERS.iter().any(|order| {
                (0..3).all(|at| {
                    let gap = moved[order[at]] - expected[at];
                    gap.abs().max_element() <= STATED_EPSILON
                })
            })
    }

    /// Whether brush `copy` lands on brush `reference`, face on face.
    pub(crate) fn carries_brush(&self, copy: &BrushFaces, reference: &BrushFaces) -> bool {
        copy.planes.len() == reference.planes.len()
            && pair_faces(reference.planes.len(), copy.planes.len(), |onto, face| {
                self.carries(copy, face, reference, onto)
            })
            .is_some()
    }

    /// The face correspondence under this motion, or `None` when some face
    /// of the reference has no face of the copy on it with its texture.
    fn face_order(&self, reference: &Instance, copy: &Instance) -> Option<FaceOrder> {
        let brush_order = |expected: &BrushFaces, brush: &BrushFaces| {
            pair_faces(expected.planes.len(), brush.planes.len(), |onto, face| {
                self.carries(brush, face, expected, onto)
            })
        };
        reference
            .brushes
            .iter()
            .zip(&copy.brushes)
            .map(|(expected, entity)| {
                expected
                    .iter()
                    .zip(entity)
                    .map(|(expected, brush)| brush_order(expected, brush))
                    .collect()
            })
            .collect()
    }
}

impl Motion {
    /// Whether `order` is a face correspondence under this motion: for each
    /// face of each reference brush it names a distinct face of the copy's
    /// brush with the same texture, on the plane that moves onto it.
    fn follows(&self, reference: &Instance, copy: &Instance, order: &FaceOrder) -> bool {
        let brush_follows = |expected: &BrushFaces, brush: &BrushFaces, order: &Vec<usize>| {
            let mut taken = vec![false; brush.planes.len()];
            expected.planes.len() == brush.planes.len()
                && order.len() == brush.planes.len()
                && order.iter().enumerate().all(|(face, &found)| {
                    found < taken.len()
                        && !std::mem::replace(&mut taken[found], true)
                        && self.carries(brush, found, expected, face)
                })
        };
        reference.brushes.len() == copy.brushes.len()
            && copy.brushes.len() == order.len()
            && reference.brushes.iter().zip(&copy.brushes).zip(order).all(
                |((expected, entity), order)| {
                    expected.len() == entity.len()
                        && entity.len() == order.len()
                        && expected
                            .iter()
                            .zip(entity)
                            .zip(order)
                            .all(|((expected, brush), order)| brush_follows(expected, brush, order))
                },
            )
    }
}

/// The motion the two groups' `_tb_transformation` keys record.
fn recorded_motion(reference: &Instance, copy: &Instance) -> Option<Motion> {
    Motion::placed(&(reference.placement? * copy.placement?.inverse()))
}

/// Motions solved from one brush: the first of the reference with three
/// faces whose normals span space, and the same brush of the copy. Each
/// choice of three same-textured faces of the copy's brush that a rigid
/// motion carries onto those three is a candidate. Faces at the same
/// positions are tried first, which is the answer wherever TrenchBroom wrote
/// both instances; the rest find a copy whose faces are listed in another
/// order.
fn solved_motions<'a>(
    reference: &'a Instance,
    copy: &'a Instance,
) -> impl Iterator<Item = Motion> + 'a {
    let brushes = reference.brushes.iter().flatten();
    let found = brushes
        .zip(copy.brushes.iter().flatten())
        .find_map(|(to, from)| Some((to, from, independent_faces(&to.planes)?)));
    found.into_iter().flat_map(|(to, from, basis)| {
        let faces = 0..from.planes.len();
        let choices = faces.clone().flat_map(move |first| {
            let faces = faces.clone();
            faces
                .clone()
                .flat_map(move |second| faces.clone().map(move |third| [first, second, third]))
        });
        std::iter::once(basis)
            .chain(choices)
            .filter_map(move |chosen| motion_between(to, basis, from, chosen))
    })
}

/// Each rigid motion that carries brush `from` onto brush `to`, face on face
/// with its texture; a box of one texture has several.
pub(crate) fn motions_between<'a>(
    from: &'a BrushFaces<'a>,
    to: &'a BrushFaces<'a>,
) -> impl Iterator<Item = Motion> + 'a {
    let faces = 0..from.planes.len();
    let choices = faces.clone().flat_map(move |first| {
        let faces = faces.clone();
        faces
            .clone()
            .flat_map(move |second| faces.clone().map(move |third| [first, second, third]))
    });
    let alike = from.planes.len() == to.planes.len();
    let basis = independent_faces(&to.planes).filter(|_| alike);
    basis.into_iter().flat_map(move |basis| {
        std::iter::once(basis)
            .chain(choices.clone())
            .filter_map(move |chosen| motion_between(to, basis, from, chosen))
            .filter(|motion| motion.carries_brush(from, to))
    })
}

/// The rigid motion that carries faces `chosen` of `from` onto faces `basis`
/// of `to`, when there is one and the textures agree.
fn motion_between(
    to: &BrushFaces,
    basis: [usize; 3],
    from: &BrushFaces,
    chosen: [usize; 3],
) -> Option<Motion> {
    let textured_alike =
        (0..3).all(|face| from.textures.get(chosen[face]) == to.textures.get(basis[face]));
    if !textured_alike {
        return None;
    }
    let normals = |planes: &[Plane], faces: [usize; 3]| {
        DMat3::from_cols(
            planes[faces[0]].normal,
            planes[faces[1]].normal,
            planes[faces[2]].normal,
        )
    };
    let (to_normals, from_normals) = (normals(&to.planes, basis), normals(&from.planes, chosen));
    if from_normals.determinant().abs() < 1e-3 {
        return None;
    }
    // Three planes fix the translation from how far each moved.
    let moved = DVec3::from_array(
        [0, 1, 2].map(|face| to.planes[basis[face]].distance - from.planes[chosen[face]].distance),
    );
    Motion::rigid(
        to_normals * from_normals.inverse(),
        to_normals.transpose().inverse() * moved,
    )
}

/// Three faces whose normals span space, as indices into `planes`.
fn independent_faces(planes: &[Plane]) -> Option<[usize; 3]> {
    let first = planes.first()?.normal;
    let second = (1..planes.len()).find(|&face| first.cross(planes[face].normal).length() > 0.1)?;
    let across = first.cross(planes[second].normal);
    let third = (1..planes.len()).find(|&face| across.dot(planes[face].normal).abs() > 0.05)?;
    Some([0, second, third])
}
