//! An instance as `place` would put another in its stead: its pivot, its turn
//! and the values it holds.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use glam::{DMat3, DVec3};

use crate::map::document::Entity;
use crate::map::edit::facing;
use crate::map::fgd::Definitions;
use crate::map::index::descriptor::shell_word;
use crate::map::index::number;
use crate::map::merge::linked::{is_square, parse_placement};
use crate::map::prefab::content::protected_keys;
use crate::map::prefab::values::{Labelled, protecting};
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
        let about = [
            (DVec3::X, ""),
            (DVec3::Y, " --rotate 90"),
            (DVec3::NEG_X, " --rotate 180"),
            (DVec3::NEG_Y, " --rotate 270"),
        ];
        let (_, turned) = about.into_iter().find(|&(x, _)| {
            let quarter = DMat3::from_cols(x, DVec3::Z.cross(x), DVec3::Z);
            turn.abs_diff_eq(quarter, UPRIGHT)
        })?;
        // `place` holds a prefab's corners to whole units unless told not to.
        let grid = match self.pivot == self.pivot.round() {
            true => "",
            false => " --grid none",
        };
        Some(format!(" --at {}{turned}{grid}", self.pivot_text()))
    }

    /// The values the instance `group` holds that are not the ones `prefab`
    /// has, as words after a `place`, in the prefab's frame. One given no
    /// place holds its facings as they stand.
    pub(super) fn values(
        this: Option<&Self>,
        view: &View<'_>,
        group: usize,
        prefab: &Labelled<'_>,
        definitions: &Definitions,
    ) -> String {
        let back = this.and_then(|stood| stood.turn);
        let back = back.map_or(DMat3::IDENTITY, |turn| turn.transpose());
        let entities = protecting(view).remove(&group).unwrap_or_default();
        let mut words = String::new();
        for entity in entities {
            let Some(own) = prefab.get(entity) else {
                continue;
            };
            let turned = facing::turned(&definitions.of_entity(entity), &entity.properties, back);
            let turned = turned.ok().flatten();
            let given = protected_keys(own);
            for key in protected_keys(entity) {
                let held = match &turned {
                    Some((facing, value)) if *facing == key => Some(value.as_str()),
                    _ => entity.property(&key),
                };
                let Some(held) = held.filter(|_| given.contains(&key)) else {
                    continue;
                };
                if own.property(&key) != Some(held) {
                    let label = entity.property(super::LABEL).unwrap_or_default();
                    words.push(' ');
                    words.push_str(&shell_word(&format!("{label}.{key}={held}")));
                }
            }
        }
        words
    }
}

/// The entities of the instance `group` that protect a key.
pub(super) fn protectors(view: &View<'_>, group: usize) -> Vec<Entity> {
    let protectors = protecting(view).remove(&group).unwrap_or_default();
    protectors.into_iter().cloned().collect()
}
