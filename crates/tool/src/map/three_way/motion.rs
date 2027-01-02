//! Whether a side moved a group or a brush entity whole, and by what: what
//! the other side did in it then goes along.
//!
//! TrenchBroom records a group's motion in `_tb_transformation`. A map a
//! generator wrote has none, and there what it holds tells: of the motions
//! that its parts name, and of the one of what holds it, the one that leaves
//! the fewest edits to explain. Where two explain it about as well, it is a
//! doubt.
//!
//! See: context/lib/build_pipeline.md §Merge

mod along;
mod case;
mod fit;
mod group;
mod named;
mod parts;

use glam::DVec3;

pub(super) use along::{Along, Came, Left, Took, copies};
use case::Case;
use fit::Fit;
pub(super) use group::{Held, of_group};
pub(super) use parts::Parts;

use crate::map::document::Entity;
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::merge_brushes::linked::{Motion, parse_placement};
use crate::map::prefab::InstanceName;
use crate::map::view::containers::TB_NAME_KEY;

pub(super) const STILL: Motion = Motion {
    rotation: glam::DMat3::IDENTITY,
    translation: DVec3::ZERO,
};

/// What became of a container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Moved {
    /// It stands where it stood.
    Not,
    By(Motion),
    /// It may have moved, or each thing in it may have.
    Unsure,
}

impl Moved {
    pub(super) fn by(motion: &Motion) -> Self {
        match motion.is_still() {
            true => Self::Not,
            false => Self::By(*motion),
        }
    }
}

/// Whether two motions carry alike, as far as what a map writes tells.
pub(super) fn alike(a: &Motion, b: &Motion) -> bool {
    a == b
        || a.rotation.abs_diff_eq(b.rotation, 1e-5)
            && a.translation.abs_diff_eq(b.translation, 1e-3)
}

/// Whether a group became an instance of a prefab, or of another one.
pub(super) fn became_instance(base: &Entity, side: &Entity) -> bool {
    let prefab = |entity: &Entity| {
        let name = entity.property(TB_NAME_KEY)?;
        Some(InstanceName::read(name)?.prefab)
    };
    prefab(side).is_some_and(|name| prefab(base) != Some(name))
}

/// Whether only the base states where a group is. One that went to where it
/// was made states nothing, nor does one that was ungrouped and grouped anew.
pub(super) fn lost_its_place(base: &Entity, side: &Entity) -> bool {
    base.property(TRANSFORMATION_KEY).is_some() && side.property(TRANSFORMATION_KEY).is_none()
}

/// The motion the placements of two versions of a group state. `None` where
/// neither holds one, or one does not read or is no rigid motion. `None` too
/// for a group that became an instance of a prefab: `extract` gives it a
/// placement by its pivot, wherever it stands.
pub(super) fn stated(base: &Entity, side: &Entity) -> Option<Motion> {
    if became_instance(base, side) {
        return None;
    }
    let (from, to) = (
        base.property(TRANSFORMATION_KEY),
        side.property(TRANSFORMATION_KEY),
    );
    if from.is_none() && to.is_none() {
        return None;
    }
    if from == to {
        return Some(STILL);
    }
    let placed = |text: Option<&str>| match text {
        Some(text) => Motion::placed(&parse_placement(text)?),
        None => Some(STILL),
    };
    let (from, to) = (placed(from)?, placed(to)?);
    let between = to.after(&from.inverse()).tidy();
    Some(if alike(&between, &STILL) {
        STILL
    } else {
        between
    })
}

/// What took what stood as `base` to where it stands as `side`. `stated` is
/// what a group's placements say; `around` is the motion of the group around
/// it; `whole` is whether the container is one object, a brush entity, whose
/// one brush moving is it moving.
pub(super) fn of(
    base: &Parts<'_>,
    side: &Parts<'_>,
    stated: Option<Motion>,
    around: &Motion,
    whole: bool,
) -> Moved {
    if let Some(motion) = stated.filter(|motion| !motion.is_still()) {
        let mut left = base.all().filter(|part| side.holds(part, &STILL));
        return match left.any(|part| !side.holds(part, &motion)) {
            false => Moved::By(motion),
            true => Moved::Unsure,
        };
    }
    if base.count() == 0 || side.count() == 0 {
        return Moved::by(around);
    }
    for motion in [around, &STILL] {
        let fit = Fit::of(base, side, motion);
        // A pad turned about its middle looks the same. Its lines do not.
        if fit.is_whole() && fit.traced == fit.brushes {
            return Moved::by(motion);
        }
    }
    if stated.is_some() {
        let motions = [around, &STILL].into_iter();
        let mut there = motions.filter(|motion| base.all().any(|part| side.holds(part, motion)));
        if let Some(motion) = there.next() {
            return Moved::by(motion);
        }
    }
    match Case::of(base, side, around, whole).told() {
        // Its placement says that it has not moved.
        Moved::By(motion) if stated.is_some() && motion != *around => Moved::Unsure,
        moved => moved,
    }
}
