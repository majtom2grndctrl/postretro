//! Which way an entity of an instance faces, in the prefab's frame.
//! TrenchBroom's turn rounds every facing to whole degrees, where the tool's
//! keeps it. Each spells it its own way, and may give a key to an entity that
//! had none, so two are held against each other as orientations, by what turns
//! would have written.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use glam::{DMat3, DVec3};

use super::content::{Content, Placed, Reads};
use crate::map::document::NodeId;
use crate::map::edit::facing::carried_origin;
use crate::map::edit::facing::{self, Facing, means_nothing, of_angles, squared};
use crate::map::merge_brushes::linked::Motion;

/// How far apart two facings may lie, in degrees, in an instance tilted off
/// the quarter turns. Each turn there rounds the last one's rounding: eight
/// about all three axes left 1.63 in a map TrenchBroom saved. Upright or on a
/// quarter turn, a facing reads as current only where it is what one more
/// turn would write, so a degree given by hand shows there.
const ROUNDED: f64 = 2.0;

/// What float noise may put between two spellings of one orientation.
const NOISE: f64 = 1e-6;

/// The facing keys of `placed`, but for `except` and the protected ones, with
/// their values as text.
pub(super) fn stated<'d>(placed: &Placed<'d>, except: Option<&str>) -> Vec<(&'d str, String)> {
    let properties = placed.entity.properties.iter();
    let mut stated: Vec<_> = properties
        .filter(|(key, _)| facing::is_facing_key(key) && except != Some(key.as_str()))
        .filter(|(key, _)| !placed.protects(key))
        .map(|(key, value)| (key.as_str(), numbers(value)))
        .collect();
    stated.sort_unstable();
    stated
}

/// `value` with each number in its shortest form, so `0.0 90 0` is `0 90 0`.
fn numbers(value: &str) -> String {
    let words = value.split_whitespace().map(|word| {
        let number: Option<f64> = word.parse().ok();
        number.map_or_else(|| word.to_string(), |number| format!("{}", number + 0.0))
    });
    words.collect::<Vec<_>>().join(" ")
}

/// The facing a motion turns on `placed`, whether it holds the key yet or
/// not: `None` when it turns none, one that does not read, or one the
/// instance keeps for itself.
pub(super) fn turning(placed: &Placed<'_>, reads: &Reads<'_>) -> Option<Facing> {
    let facing = facing::facing(&placed.class(reads), &placed.entity.properties).ok()??;
    (facing.reads && !placed.protects(facing.key)).then_some(facing)
}

/// Whether `copy`, in an instance standing in `frame`, faces as `original`
/// does in the prefab. No key and one that says no turn are alike only where
/// a turn itself would add that key: a `light_sun` with none shines straight
/// down, and `angles` hides an `angle` beside it from the compiler.
pub(super) fn alike(
    original: &Placed<'_>,
    copy: &Placed<'_>,
    frame: &Motion,
    reads: &Reads<'_>,
) -> bool {
    let Some(stood) = turning(original, reads) else {
        return stated(original, None) == stated(copy, None);
    };
    let key = stood.key;
    if stated(original, Some(key)) != stated(copy, Some(key)) {
        return false;
    }
    let Some(stands) = turning(copy, reads).filter(|stands| stands.key == key) else {
        return false;
    };
    let added = original.entity.property(key).is_none() || squared(&frame.rotation).is_none();
    added && means_nothing(&original.class(reads), key) || reads_as(&stood, &stands, frame)
}

/// Whether `stands`, in an instance standing in `frame`, is `stood` of the
/// prefab, as it is or as turns round it.
fn reads_as(stood: &Facing, stands: &Facing, frame: &Motion) -> bool {
    turns_onto(stood, stands, frame)
        || squared(&frame.rotation).is_none()
            && !upright(frame)
            && apart(stands.rotation, frame.rotation * stood.rotation) <= ROUNDED
}

/// Whether `frame` turns about the vertical alone, mirrored or not. Such a
/// turn leaves pitch and roll as they are.
fn upright(frame: &Motion) -> bool {
    (frame.rotation.z_axis.z.abs() - 1.0).abs() < NOISE
}

/// Whether `stands` is what `stood` may read as once turned by `frame`: as it
/// is where the tool turned it, in whole degrees where TrenchBroom did. The
/// turns that made the frame may have rounded it before the last did.
fn turns_onto(stood: &Facing, stands: &Facing, frame: &Motion) -> bool {
    let onto = |rotation: &DMat3| same_way(rotation, &stands.rotation);
    let exact = squared(&frame.rotation).and_then(|linear| stood.angles_after(linear));
    if exact.is_some_and(|angles| onto(&of_angles(angles))) {
        return true;
    }
    let rounded = written(stood, DMat3::IDENTITY);
    let before = std::iter::once(stood.rotation).chain(rounded);
    if frame.is_shift() {
        return before.into_iter().any(|rotation| onto(&rotation));
    }
    before.into_iter().any(|rotation| {
        let stood = stood.describing(rotation);
        written(&stood, frame.rotation).iter().any(onto)
    })
}

/// Each rotation a turn of `facing` by `linear` may write, in whole degrees.
/// Half a degree goes up or down by the side it was turned from.
fn written(facing: &Facing, linear: DMat3) -> Vec<DMat3> {
    let angles = facing.angles_after(linear);
    angles.map_or_else(Vec::new, |angles| {
        each(angles.map(|angle| {
            let (down, up) = ((angle - NOISE).round(), (angle + NOISE).round());
            if down == up { vec![up] } else { vec![up, down] }
        }))
    })
}

/// The rotation of each yaw, pitch and roll there is to choose.
fn each(ways: [Vec<f64>; 3]) -> Vec<DMat3> {
    let [yaws, pitches, rolls] = &ways;
    let turned = yaws.iter().flat_map(|&yaw| {
        let pitched = pitches.iter().map(move |&pitch| (yaw, pitch));
        pitched.flat_map(|(yaw, pitch)| rolls.iter().map(move |&roll| [yaw, pitch, roll]))
    });
    turned.map(of_angles).collect()
}

/// Whether two rotations send +x and +z the same way, which is all a facing
/// key says of a mirrored entity.
fn same_way(a: &DMat3, b: &DMat3) -> bool {
    a.x_axis.abs_diff_eq(b.x_axis, NOISE) && a.z_axis.abs_diff_eq(b.z_axis, NOISE)
}

/// The angle, in degrees, between two orientations as they send +x and +z.
fn apart(a: DMat3, b: DMat3) -> f64 {
    let between = |a: DVec3, b: DVec3| a.angle_between(b).to_degrees();
    between(a.x_axis, b.x_axis).max(between(a.z_axis, b.z_axis))
}

/// Which angles between whole degrees an instance's facings are taken to have
/// had in the prefab, where a turn may have rounded them. Tried in turn, the
/// ones that give most facings one way to read first, so a prefab may hold
/// any number of lamps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Halves {
    /// None: each angle was whole.
    None,
    /// Those the prefab holds now, where they may read as the instance's.
    Present,
    /// The sixteenths of a turn authors aim by: 23 degrees was 22.5.
    Sixteenths,
    /// Any, and each both ways.
    Any,
}

impl Halves {
    /// The angles to try for one that a turn back makes `angle`, `exact` where
    /// the tool rounds no such turn.
    fn near(self, angle: f64, exact: bool) -> Vec<f64> {
        const SIXTEENTH: f64 = 22.5;
        let whole = angle.round();
        let odd = 2.0 * ((angle / SIXTEENTH - 1.0) / 2.0).round() + 1.0;
        let sixteenth = odd * SIXTEENTH;
        // Off the quarter turns, turning back rounds too.
        let mut near = vec![whole, whole - 1.0, whole + 1.0];
        if exact && (angle - whole).abs() > NOISE {
            near.insert(0, angle);
        }
        match self {
            Self::None | Self::Present => {}
            Self::Sixteenths if (sixteenth - angle).abs() <= 0.5 + NOISE => near = vec![sixteenth],
            Self::Sixteenths => {}
            // An angle along an axis was meant to be.
            Self::Any if whole % 90.0 == 0.0 => {}
            Self::Any => near.extend([whole - 0.5, whole + 0.5]),
        }
        near
    }
}

/// A facing key and the rotation it says; `None` where an entity need not
/// hold the key to face so.
pub(super) type Said = Option<(&'static str, DMat3)>;

/// A facing the prefab holds now.
struct Aim {
    class: String,
    /// Where the entity stands; `None` for a brush entity.
    origin: Option<DVec3>,
    facing: Facing,
    said: Said,
}

/// The facings a prefab holds now. One that a turn rounds to what an instance
/// holds is taken for the one the instance was made with.
#[derive(Default)]
pub(crate) struct Aims(Vec<Aim>);

/// How near two places are one, in units.
const NEAR: f64 = 0.05;

impl Aims {
    pub(crate) fn of(prefab: &Content<'_>, reads: &Reads<'_>) -> Self {
        let mut aims = Vec::new();
        let mut groups = vec![&prefab.held];
        while let Some(held) = groups.pop() {
            groups.extend(&held.groups);
            aims.extend(held.entities.iter().filter_map(|placed| {
                let facing = turning(placed, reads)?;
                Some(Aim {
                    class: placed.entity.classname().to_string(),
                    origin: placed.origin,
                    said: said(placed, &facing, facing.rotation, reads),
                    facing,
                })
            }));
        }
        Self(aims)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The facings in `instance`, each with its entity, that no turn back
    /// tells alone, but only these.
    pub(super) fn rounded(
        &self,
        instance: &Content<'_>,
        reads: &Reads<'_>,
    ) -> Vec<(NodeId, &'static str)> {
        let frame = &instance.frame;
        if squared(&frame.rotation).is_some() {
            return Vec::new();
        }
        let mut rounded = Vec::new();
        let mut groups = vec![&instance.held];
        while let Some(held) = groups.pop() {
            groups.extend(&held.groups);
            rounded.extend(held.entities.iter().filter_map(|placed| {
                let stands = turning(placed, reads)?;
                let own = self.of_placed(placed, &stands, frame, reads);
                let alone = [Halves::None, Halves::Sixteenths]
                    .into_iter()
                    .any(|halves| {
                        let back = before(placed, frame, halves, self, reads);
                        back.iter().any(|back| own.iter().any(|own| one(own, back)))
                    });
                (!own.is_empty() && !alone).then_some((placed.entity.id, stands.key))
            }));
        }
        rounded
    }

    /// What those say that `placed`, which faces as `stands` in an instance
    /// standing in `frame`, may have been: those that stand where it
    /// does, or else each of its class.
    fn of_placed(
        &self,
        placed: &Placed<'_>,
        stands: &Facing,
        frame: &Motion,
        reads: &Reads<'_>,
    ) -> Vec<Said> {
        let class = placed.class(reads);
        let nothing = means_nothing(&class, stands.key);
        let alike = |aim: &&Aim| {
            aim.class == class.name
                && aim.facing.key == stands.key
                && (nothing && aim.said.is_none() || reads_as(&aim.facing, stands, frame))
        };
        let alike: Vec<&Aim> = self.0.iter().filter(alike).collect();
        let place = placed
            .origin
            .and_then(|origin| carried_origin(&frame.inverse(), &class, origin));
        let here = |aim: &&Aim| {
            let both = aim.origin.zip(place);
            both.is_some_and(|(own, place)| own.abs_diff_eq(place, NEAR))
        };
        let anywhere = !alike.iter().any(here);
        let mut found: Vec<Said> = Vec::new();
        for aim in alike.iter().filter(|aim| anywhere || here(aim)) {
            if !found.iter().any(|known| one(known, &aim.said)) {
                found.push(aim.said);
            }
        }
        found
    }
}

/// Whether two say one facing.
fn one(a: &Said, b: &Said) -> bool {
    match (a, b) {
        (Some((_, a)), Some((_, b))) => same_way(a, b),
        (a, b) => a.is_none() && b.is_none(),
    }
}

/// `facing` of `placed` where it is turned to `rotation`, as content states it.
fn said(placed: &Placed<'_>, facing: &Facing, rotation: DMat3, reads: &Reads<'_>) -> Said {
    let still = same_way(&rotation, &DMat3::IDENTITY);
    (!(still && is_given(placed, facing.key, reads))).then_some((facing.key, rotation))
}

/// Each facing the entity `placed` may have in the prefab, given what it
/// holds in an instance standing in `frame`. In the prefab itself, the one it
/// holds comes first.
pub(super) fn before(
    placed: &Placed<'_>,
    frame: &Motion,
    halves: Halves,
    aims: &Aims,
    reads: &Reads<'_>,
) -> Vec<Said> {
    let Some(stands) = turning(placed, reads) else {
        return vec![None];
    };
    let key = stands.key;
    if halves == Halves::Present {
        let present = aims.of_placed(placed, &stands, frame, reads);
        if !present.is_empty() {
            return present;
        }
    }
    // Turn upon turn may leave any such `angle` where the prefab has none.
    if means_nothing(&placed.class(reads), key)
        && (halves != Halves::None || placed.entity.property(key).is_none())
    {
        return vec![None];
    }
    let mut found: Vec<DMat3> = Vec::new();
    if frame.is_shift() {
        found.push(stands.rotation);
    }
    let back = frame.inverse().rotation;
    let square = squared(&back);
    let near = stands.angles_after(square.unwrap_or(back));
    let near = near.map_or_else(Vec::new, |near| {
        let [yaw, pitch, roll] = near;
        let ways = |angle: f64| halves.near(angle, square.is_some());
        each(match stands.is_flat() {
            true => [ways(yaw), vec![pitch.round()], vec![roll.round()]],
            false => near.map(ways),
        })
    });
    for rotation in near {
        let known = found.iter().any(|found| same_way(found, &rotation));
        if !known && turns_onto(&stands.describing(rotation), &stands, frame) {
            found.push(rotation);
        }
    }
    if found.is_empty() {
        found.push(stands.rotation);
    }
    let found = found.into_iter();
    found
        .map(|rotation| said(placed, &stands, rotation, reads))
        .collect()
}

/// Whether a turn gives `key` to an entity as `placed` that lacks it, so that
/// one saying no turn says nothing.
fn is_given(placed: &Placed<'_>, key: &str, reads: &Reads<'_>) -> bool {
    let properties = placed.entity.properties.iter();
    let others: Vec<_> = properties
        .filter(|(held, _)| held != key)
        .cloned()
        .collect();
    let given = facing::facing(&placed.class(reads), &others);
    given.is_ok_and(|given| given.is_some_and(|given| given.key == key))
}
