//! A prefab's version: a digest of its content, and whether an instance
//! holds the content a version names.
//!
//! Every number is rounded to a step, so that TrenchBroom's own rounding does
//! not show. A number that lies near the edge between two steps may have
//! fallen from the other one in the prefab, so an instance is tried both
//! ways. Other content matches by chance at most about once in 210,000
//! instances: 32 bits against [`MOST_FORMS`] tries for each of [`DOUBTS`] and
//! of [`Halves`].
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use glam::DVec3;

use super::content::{Content, Held, Placed, Reads};
use super::facing::{self, Aims, Halves};
use super::projection::{Projection, trailing};
use super::same::holds_slid;
use crate::map::document::{Brush, Face, SurfaceField};
use crate::map::edit::facing::carried_origin;
use crate::map::geometry::Plane;
use crate::map::merge_brushes::linked::Motion;

/// The letter of the one method there is.
const METHOD: char = 'a';

/// How many ways of rounding an instance are tried before it counts as
/// edited.
const MOST_FORMS: usize = 1 << 10;

/// The parts of its slack a number may have strayed by, tried in turn. A
/// large prefab holds many numbers near an edge, too many to try each both
/// ways; the nearer the edge, the likelier it fell from the other side.
const DOUBTS: [f64; 5] = [1.0, 0.25, 0.0625, 0.015625, 0.0];

/// A version as an instance's name gives it: the method's letter and eight
/// hex digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Version(u32);

impl Version {
    /// `None` for text of another form, or another method's.
    pub(crate) fn read(text: &str) -> Option<Self> {
        let digits = text.strip_prefix(METHOD)?;
        let plain = |digit: u8| digit.is_ascii_digit() || (b'a'..=b'f').contains(&digit);
        (digits.len() == 8 && digits.bytes().all(plain))
            .then(|| u32::from_str_radix(digits, 16).ok().map(Self))
            .flatten()
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{METHOD}{:08x}", self.0)
    }
}

/// The version of `prefab` as it stands.
pub(crate) fn version(prefab: &Content<'_>, reads: &Reads<'_>) -> Version {
    let forms = Forms {
        frame: prefab.frame,
        reads: *reads,
        doubt: 0.0,
        halves: Halves::None,
        aims: &Aims::default(),
    };
    let only = forms.of(&prefab.held);
    told(
        only.and_then(|forms| forms.first().copied())
            .unwrap_or_default(),
    )
}

/// Whether `instance` holds the content of the prefab version `version`.
/// `aims` is what its prefab holds now, where that is known.
pub(crate) fn matches_version(
    instance: &Content<'_>,
    version: Version,
    aims: &Aims,
    reads: &Reads<'_>,
) -> bool {
    way_to(instance, version, aims, reads).is_some()
}

/// Whether `instance` holds so much that may have been rounded that no
/// version is told by it.
pub(super) fn is_past_telling(instance: &Content<'_>, aims: &Aims, reads: &Reads<'_>) -> bool {
    let way = Way {
        halves: Halves::None,
        doubt: 0.0,
        at: 0,
    };
    way.forms(instance, aims, reads).is_none()
}

/// The version of `after`, which is `before` but for the names of textures,
/// where `before` held the content of `version`: the one a prefab that held
/// it too has once its textures take those names. `reads` is of `before`, and
/// `now` of `after`.
pub(super) fn carried(
    (before, reads): (&Content<'_>, &Reads<'_>),
    (after, now): (&Content<'_>, &Reads<'_>),
    version: Version,
    aims: &Aims,
) -> Option<Version> {
    // A name decides no rounding, so the same way of it stands at the same
    // place among the forms of both.
    let way = way_to(before, version, aims, reads)?;
    let forms = way.forms(after, aims, now)?;
    forms.get(way.at).copied().map(told)
}

/// One way of rounding what an instance holds.
struct Way {
    halves: Halves,
    doubt: f64,
    at: usize,
}

impl Way {
    fn forms(&self, instance: &Content<'_>, aims: &Aims, reads: &Reads<'_>) -> Tried {
        let forms = Forms {
            frame: instance.frame,
            reads: *reads,
            doubt: self.doubt,
            halves: self.halves,
            aims,
        };
        forms.of(&instance.held)
    }
}

/// The way `instance` rounds to the content of `version`, if one does.
fn way_to(instance: &Content<'_>, version: Version, aims: &Aims, reads: &Reads<'_>) -> Option<Way> {
    // The digest wraps it away.
    if holds_slid(instance, reads) {
        return None;
    }
    let halves: &[Halves] = match (turns(&instance.held, reads), aims.is_empty()) {
        (false, _) => &[Halves::None],
        (true, true) => &[Halves::None, Halves::Sixteenths, Halves::Any],
        (true, false) => {
            use Halves::{Any, None, Present, Sixteenths};
            &[None, Present, Sixteenths, Any]
        }
    };
    halves.iter().find_map(|&halves| {
        DOUBTS.into_iter().find_map(|doubt| {
            let way = Way {
                halves,
                doubt,
                at: 0,
            };
            let mut forms = way.forms(instance, aims, reads)?.into_iter();
            let at = forms.position(|form| told(form) == version)?;
            Some(Way { at, ..way })
        })
    })
}

/// Whether anything in `held` faces a way a turn writes.
fn turns(held: &Held<'_>, reads: &Reads<'_>) -> bool {
    let mut entities = held.entities.iter();
    entities.any(|placed| facing::turning(placed, reads).is_some())
        || held.groups.iter().any(|group| turns(group, reads))
}

fn told(form: u128) -> Version {
    Version((form >> 96) as u32)
}

/// Steps to the unit, and how far a value may have strayed, in units.
#[derive(Clone, Copy)]
struct Step {
    to_the_unit: f64,
    slack: f64,
}

/// A point a face states. TrenchBroom snaps one by up to 0.001 at a turn.
const STATED: Step = Step {
    to_the_unit: 64.0,
    slack: 0.003,
};

/// Texels a unit, along each axis. A scale of 4 made 4.01 is ten steps.
const GRADIENT: Step = Step {
    to_the_unit: 16384.0,
    slack: 2e-6,
};

/// A texel. TrenchBroom holds an offset in `f32` and wraps it at each motion.
const TEXEL: Step = Step {
    to_the_unit: 16.0,
    slack: 5e-4,
};

/// Where a point entity stands. TrenchBroom saves an `origin` to six digits;
/// its finest grid step is 0.125.
const ORIGIN: Step = Step {
    to_the_unit: 8.0,
    slack: 0.005,
};

/// An entry of a rotation.
const TURN: Step = Step {
    to_the_unit: 1024.0,
    slack: 0.0,
};

/// Where the edges between steps lie: off the middle, so that no value an
/// author types, such as half a step, stands on one.
const EDGE: f64 = 0.7;

impl Step {
    fn rounded(self, value: f64) -> i64 {
        (value * self.to_the_unit + EDGE).floor() as i64
    }

    fn value(self, step: i64) -> f64 {
        step as f64 / self.to_the_unit
    }
}

struct Forms<'r> {
    frame: Motion,
    reads: Reads<'r>,
    /// How much of its slack a number may have strayed by; none in a prefab.
    doubt: f64,
    halves: Halves,
    aims: &'r Aims,
}

/// `None` past [`MOST_FORMS`].
type Tried = Option<Vec<u128>>;

impl Forms<'_> {
    /// Each number `held` may digest to.
    fn of(&self, held: &Held<'_>) -> Tried {
        let brushes = held.brushes.iter().map(|brush| self.brush(brush));
        let entities = held.entities.iter().map(|placed| self.entity(placed));
        let groups = held.groups.iter().map(|group| self.of(group));
        let own = Writer::new(b"group").text(held.name);
        gathered(&[own], brushes.chain(entities).chain(groups))
    }

    fn entity(&self, placed: &Placed<'_>) -> Tried {
        let mut own = Writer::new(b"entity").count(placed.protected.len());
        for key in &placed.protected {
            own = own.text(key);
        }
        let plain = placed.plain();
        own = own.count(plain.len());
        for (key, value) in plain {
            own = own.text(key).text(value);
        }
        let turning = facing::turning(placed, &self.reads).map(|facing| facing.key);
        for (key, value) in facing::stated(placed, turning) {
            own = own.text(key).text(&value);
        }
        let mut owns = Vec::new();
        for said in facing::before(placed, &self.frame, self.halves, self.aims, &self.reads) {
            let mut own = own.clone();
            if let Some((key, rotation)) = said {
                own = own.text(key);
                for entry in rotation.to_cols_array() {
                    own = own.number(TURN.rounded(entry));
                }
            }
            owns.push(own);
        }
        if let Some(origin) = placed.origin.filter(|_| !placed.protects("origin")) {
            let class = placed.class(&self.reads);
            // Where the class is unknown TrenchBroom may turn it about
            // another centre; the instance then reads as edited.
            let origin = carried_origin(&self.frame.inverse(), &class, origin)
                .unwrap_or_else(|| self.frame.inverse().point(origin));
            owns = self.each(owns, &origin.to_array(), ORIGIN)?;
        }
        gathered(
            &owns,
            placed.entity.brushes.iter().map(|brush| self.brush(brush)),
        )
    }

    fn brush(&self, brush: &Brush) -> Tried {
        gathered(
            &[Writer::new(b"brush")],
            brush.faces.iter().map(|face| self.face(face)),
        )
    }

    fn face(&self, face: &Face) -> Tried {
        let mut own = Writer::new(b"face").text(&face.surface.texture);
        for field in trailing(face) {
            own = match field {
                SurfaceField::Number(number) => own.text(&format!("{}", number + 0.0)),
                SurfaceField::Word(word) => own.text(word),
            };
        }
        let back = self.frame.inverse();
        let mut points = face.points.map(|point| back.point(point));
        if self.frame.mirrors() {
            points.swap(1, 2);
        }
        let stated: Vec<f64> = points.iter().flat_map(|point| point.to_array()).collect();
        let projection = Projection::of(face, &self.frame);
        // By what the level draws alike: an instance whose offsets a motion
        // wrapped by one texel, for want of the texture in the editor, reads
        // as edited once its prefab changes. A size of one here would hide an
        // edit by whole texels, and an update would drop it.
        let size = (self.reads.wraps)(&face.surface.texture).drawn;
        let mut forms = Vec::new();
        for steps in self.rounded(&stated, STATED)? {
            let points = in_turn([0, 3, 6].map(|at| [steps[at], steps[at + 1], steps[at + 2]]));
            let own = points
                .iter()
                .flatten()
                .fold(own.clone(), |own, &step| own.number(step));
            let Some(projection) = projection else {
                forms.push(own);
                continue;
            };
            // Read at the points as rounded, which the prefab's own face
            // rounds to as well, so nothing a turn strayed by enters.
            let points = points.map(|point| DVec3::from_array(point.map(|at| STATED.value(at))));
            let normal = Plane::from_points(&points)
                .or_else(|| Plane::from_points(&face.points.map(|point| back.point(point))))
                .map_or(DVec3::ZERO, |plane| plane.normal);
            let [u, v] = projection.drawn(normal).map(|along| along.to_array());
            let owns = self.each(vec![own], &[u, v].concat(), GRADIENT)?;
            let texel = projection.at(points[0]).to_array();
            for texel in self.rounded(&texel, TEXEL)? {
                let wrapped = [0, 1].map(|axis| {
                    texel[axis].rem_euclid(i64::from(size[axis]) * TEXEL.to_the_unit as i64)
                });
                forms.extend(
                    owns.iter()
                        .map(|own| own.clone().number(wrapped[0]).number(wrapped[1])),
                );
            }
            if forms.len() > MOST_FORMS {
                return None;
            }
        }
        Some(forms.into_iter().map(Writer::finish).collect())
    }

    /// `owns`, each with every rounding of `values` written after it.
    fn each(&self, owns: Vec<Writer>, values: &[f64], step: Step) -> Option<Vec<Writer>> {
        let rounded = self.rounded(values, step)?;
        let forms = owns.iter().flat_map(|own| {
            rounded.iter().map(|steps| {
                steps
                    .iter()
                    .fold(own.clone(), |own, &step| own.number(step))
            })
        });
        (owns.len() * rounded.len() <= MOST_FORMS).then(|| forms.collect())
    }

    /// Every way to round `values`, the nearest first.
    fn rounded(&self, values: &[f64], step: Step) -> Option<Vec<Vec<i64>>> {
        let mut ways = vec![Vec::with_capacity(values.len())];
        for &value in values {
            let nearest = step.rounded(value);
            let stray = step.slack * self.doubt;
            let other = [value - stray, value + stray]
                .map(|value| step.rounded(value))
                .into_iter()
                .find(|&other| other != nearest);
            let with = |ways: &[Vec<i64>], step: i64| -> Vec<Vec<i64>> {
                ways.iter()
                    .map(|way| [way.as_slice(), &[step]].concat())
                    .collect()
            };
            let mut next = with(&ways, nearest);
            next.extend(other.into_iter().flat_map(|other| with(&ways, other)));
            if next.len() > MOST_FORMS {
                return None;
            }
            ways = next;
        }
        Some(ways)
    }
}

/// A face's points from the least one on, in the order they turn: every
/// writer keeps that order, and it is what says which side is out.
fn in_turn(points: [[i64; 3]; 3]) -> [[i64; 3]; 3] {
    let least = (0..3).min_by_key(|&at| points[at]).unwrap_or_default();
    [0, 1, 2].map(|at| points[(least + at) % 3])
}

/// Each of `owns` over each sum its parts may come to: a sum, so that the
/// order of the parts does not count.
fn gathered(owns: &[Writer], parts: impl Iterator<Item = Tried>) -> Tried {
    let mut sums = vec![0u128];
    let mut count = 0;
    for part in parts {
        let part = part?;
        count += 1;
        if sums.len() * part.len() > MOST_FORMS {
            return None;
        }
        sums = part
            .iter()
            .flat_map(|part| sums.iter().map(|sum| sum.wrapping_add(*part)))
            .collect();
    }
    let forms = owns.iter().flat_map(|own| {
        sums.iter()
            .map(|sum| own.clone().count(count).bytes(&sum.to_le_bytes()).finish())
    });
    (owns.len() * sums.len() <= MOST_FORMS).then(|| forms.collect())
}

/// Bytes to digest, each text with its length so that none runs into the
/// next.
#[derive(Clone)]
struct Writer(blake3::Hasher);

impl Writer {
    fn new(kind: &[u8]) -> Self {
        Self(blake3::Hasher::new()).count(kind.len()).bytes(kind)
    }

    fn bytes(mut self, bytes: &[u8]) -> Self {
        self.0.update(bytes);
        self
    }

    fn number(self, number: i64) -> Self {
        self.bytes(&number.to_le_bytes())
    }

    fn count(self, count: usize) -> Self {
        self.bytes(&(count as u64).to_le_bytes())
    }

    fn text(self, text: &str) -> Self {
        self.count(text.len()).bytes(text.as_bytes())
    }

    fn finish(self) -> u128 {
        let mut half = [0; 16];
        half.copy_from_slice(&self.0.finalize().as_bytes()[..16]);
        u128::from_le_bytes(half)
    }
}
