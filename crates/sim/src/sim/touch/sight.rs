//! Where each player looks, and how far off that line an item lies.
//! See: context/lib/items.md §5

use std::collections::HashMap;

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry};

use crate::body_line::BodyLine;

/// A view as pitch and yaw, in radians.
pub(crate) type Look = (f32, f32);

/// Each pawn's view on this tick.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Looks<'a> {
    pub(crate) local: Option<(EntityId, Look)>,
    pub(crate) remote: &'a HashMap<EntityId, Look>,
}

impl Looks<'_> {
    /// The line `pawn` looks along. `None` for a player who has yet to send a
    /// command: nobody knows where they look.
    pub(super) fn sight_of(&self, registry: &EntityRegistry, pawn: EntityId) -> Option<Sight> {
        let (pitch, yaw) = self
            .local
            .filter(|&(local, _)| local == pawn)
            .map(|(_, look)| look)
            .or_else(|| self.remote.get(&pawn).copied())?;
        let along = Vec3::new(
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        );
        let eye = BodyLine::of(registry, pawn, 0.0)?.eye;
        (along.is_finite() && eye.is_finite()).then_some(Sight { eye, along })
    }
}

/// A player's line of sight.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sight {
    eye: Vec3,
    along: Vec3,
}

impl Sight {
    /// The angle between the line and `point`, in radians. A point at the eye
    /// is on the line.
    pub(super) fn angle_to(&self, point: Vec3) -> f32 {
        let to_point = point - self.eye;
        // Exact near zero, where an arc cosine is not.
        self.along
            .cross(to_point)
            .length()
            .atan2(self.along.dot(to_point))
    }
}
