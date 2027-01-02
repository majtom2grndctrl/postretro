//! Where an instance stands, as `place` would put another in its stead.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use glam::{DMat3, DVec3};

use crate::map::index::number;
use crate::map::merge_brushes::linked::{Motion, is_square, parse_placement};
use crate::map::prefab::places::quarters;
use crate::map::view::View;

/// Slack on a cosine between two axes that a shear would part.
const UPRIGHT: f64 = 1e-6;

/// Where an instance stands.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stood {
    pub(super) pivot: DVec3,
    /// Its turn, a mirroring included, with any scale left out; `None` for a
    /// sheared one.
    turn: Option<DMat3>,
}

impl Stood {
    /// `None` where the map no longer says.
    pub(super) fn of(view: &View<'_>, group: usize) -> Option<Self> {
        let entity = &view.document.entities[view.groups[group].source];
        let Some(text) = entity.property("_tb_transformation") else {
            return Some(Self {
                pivot: DVec3::ZERO,
                turn: Some(DMat3::IDENTITY),
            });
        };
        let placed = parse_placement(text)?;
        let linear = DMat3::from_mat4(placed);
        let axes = [linear.x_axis, linear.y_axis, linear.z_axis].map(DVec3::normalize_or_zero);
        let apart = |a: DVec3, b: DVec3| a.dot(b).abs() < UPRIGHT;
        let whole = axes.iter().all(|axis| *axis != DVec3::ZERO)
            && apart(axes[0], axes[1])
            && apart(axes[1], axes[2])
            && apart(axes[2], axes[0]);
        Some(Self {
            pivot: placed.w_axis.truncate(),
            turn: whole.then(|| {
                let turn = DMat3::from_cols(axes[0], axes[1], axes[2]);
                match is_square(&turn) {
                    true => DMat3::from_cols(axes[0].round(), axes[1].round(), axes[2].round()),
                    false => turn,
                }
            }),
        })
    }

    pub(super) fn at(place: &Motion) -> Self {
        Self {
            pivot: place.translation,
            turn: Some(place.rotation),
        }
    }

    /// From the frame of its prefab to here, its scale left out, and its turn
    /// too where that is sheared.
    pub(super) fn motion(&self) -> Motion {
        Motion {
            rotation: self.turn.unwrap_or(DMat3::IDENTITY),
            translation: self.pivot,
        }
    }

    /// The same place, for a prefab made of what stands at `other`, in the
    /// map's own axes.
    pub(super) fn beside(&self, other: &Self) -> Self {
        let turn = self.turn.zip(other.turn);
        Self {
            pivot: self.pivot,
            turn: turn.map(|(own, other)| own * other.transpose()),
        }
    }

    pub(super) fn pivot_text(&self) -> String {
        number::point(self.pivot)
    }

    /// The options `place` takes to put an instance here; `None` for one
    /// sheared, mirrored or off the quarter turns about the vertical.
    pub(super) fn options(&self) -> Option<String> {
        let turn = self.turn?;
        let quarter = |(held, _): &(DMat3, u32)| turn.abs_diff_eq(*held, UPRIGHT);
        let turned = match quarters().into_iter().find(quarter)?.1 {
            0 => String::new(),
            degrees => format!(" --rotate {degrees}"),
        };
        // `place` holds a prefab's corners to whole units unless told not to.
        let grid = match self.pivot == self.pivot.round() {
            true => "",
            false => " --grid none",
        };
        Some(format!(" --at {}{turned}{grid}", self.pivot_text()))
    }
}
