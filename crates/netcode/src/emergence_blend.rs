// Emergence offset: a remote player's projectile draws its first frame at its
// shooter's launch point and converges onto its sampled flight by travel. The
// pure blend shared by both seats, and the only writer of the registry offset.
// See: context/lib/entity_model.md §5 (Per-Entity Transform Interpolation) ·
// context/lib/networking.md §Time sync (Remote entities live on the render tick)

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry};

/// The longest starting offset seeded: a launch point further from its shot
/// than this is implausible (a teleport, a respawn, a stale pose). Covers the
/// measured worst case under the 45/60/5 lag preset, about 4 m.
pub(crate) const MAX_EMERGENCE_OFFSET: f32 = 6.0;
/// A starting offset shorter than this is no visible offset.
pub(crate) const MIN_EMERGENCE_OFFSET: f32 = 0.01;
/// The blend converges by this much of the shot's flight, or by
/// [`CONVERGENCE_OFFSET_FACTOR`] times the starting offset's length of travel,
/// whichever is longer.
pub(crate) const CONVERGENCE_SECONDS: f32 = 0.120;
pub(crate) const CONVERGENCE_OFFSET_FACTOR: f32 = 1.1;
/// Below this alignment between the flight and a contact plane's normal the
/// plane is treated as already reached.
const MIN_PLANE_ALIGNMENT: f32 = 1.0e-3;

/// The shooter a launch point is resolved for: the entity drawn on this seat
/// and its drawn eye height above its presented pose, at the drawn tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaunchShooter {
    pub entity: EntityId,
    pub eye_height: f32,
}

/// The collapse a contact known inside the blend adds: the weight falls with
/// the flight's remaining travel to the contact plane.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Collapse {
    plane_travel: f32,
    from_travel: f32,
    from_weight: f32,
}

/// One shot's blend, fixed at its seed: the offset never re-reads its shooter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EmergenceBlend {
    /// The flight's pose on the seed frame.
    s0: Vec3,
    /// Unit flight direction.
    direction: Vec3,
    /// Launch point minus `s0`: the offset at zero travel.
    offset: Vec3,
    /// Travel over which the uncollapsed weight falls from one to zero.
    length: f32,
    /// Furthest travel along `direction` seen so far.
    travel: f32,
    collapse: Option<Collapse>,
}

impl EmergenceBlend {
    /// Plan a blend from `launch` onto a flight at `s0` moving along
    /// `direction` at `speed` (m/s). `None` when the offset is non-finite,
    /// shorter than [`MIN_EMERGENCE_OFFSET`] or longer than
    /// [`MAX_EMERGENCE_OFFSET`], or when the launch point is not behind `s0`
    /// along the flight: a seeded offset never carries the drawn pose further
    /// along the flight than its sampled pose.
    pub(crate) fn plan(launch: Vec3, s0: Vec3, direction: Vec3, speed: f32) -> Option<Self> {
        let direction = direction.try_normalize()?;
        if !s0.is_finite() || !speed.is_finite() || speed <= 0.0 {
            return None;
        }
        let offset = launch - s0;
        let length = offset.length();
        if !offset.is_finite()
            || !length.is_finite()
            || !(MIN_EMERGENCE_OFFSET..=MAX_EMERGENCE_OFFSET).contains(&length)
            || offset.dot(direction) >= 0.0
        {
            return None;
        }
        let convergence = (CONVERGENCE_OFFSET_FACTOR * length).max(speed * CONVERGENCE_SECONDS);
        if !convergence.is_finite() || convergence <= 0.0 {
            return None;
        }
        Some(Self {
            s0,
            direction,
            offset,
            length: convergence,
            travel: 0.0,
            collapse: None,
        })
    }

    /// The unit flight direction travel is measured along.
    pub(crate) fn direction(&self) -> Vec3 {
        self.direction
    }

    /// The launch point this blend starts at.
    pub(crate) fn launch(&self) -> Vec3 {
        self.s0 + self.offset
    }

    /// The flight's travel at which it reaches the plane through `point`
    /// normal to `normal`. A plane the flight runs along or away from counts
    /// as reached at the current travel.
    pub(crate) fn plane_travel(&self, point: Vec3, normal: Vec3) -> f32 {
        let alignment = self.direction.dot(normal);
        if !alignment.is_finite() || alignment <= MIN_PLANE_ALIGNMENT {
            return self.travel;
        }
        let travel = (point - self.s0).dot(normal) / alignment;
        if travel.is_finite() {
            travel
        } else {
            self.travel
        }
    }

    fn uncollapsed_weight(&self, travel: f32) -> f32 {
        1.0 - travel / self.length
    }

    fn weight(&self, travel: f32) -> f32 {
        let weight = self.uncollapsed_weight(travel);
        match self.collapse {
            None => weight,
            Some(collapse) => {
                let span = collapse.plane_travel - collapse.from_travel;
                if span <= 0.0 || travel >= collapse.plane_travel {
                    return 0.0;
                }
                let collapsed = collapse.from_weight * (collapse.plane_travel - travel) / span;
                weight.min(collapsed)
            }
        }
    }

    /// Advance with this frame's raw flight pose `s` and, once a contact is
    /// known, its plane's travel. Travel never decreases, so the offset holds
    /// while the flight holds and never steps backward. Returns this frame's
    /// offset, or `None` once it has converged.
    pub(crate) fn advance(&mut self, s: Vec3, contact_plane_travel: Option<f32>) -> Option<Vec3> {
        let along = (s - self.s0).dot(self.direction);
        if along.is_finite() {
            self.travel = self.travel.max(along);
        }
        if self.collapse.is_none()
            && let Some(plane_travel) = contact_plane_travel
        {
            self.collapse = Some(Collapse {
                plane_travel,
                from_travel: self.travel,
                from_weight: self.uncollapsed_weight(self.travel),
            });
        }
        let weight = self.weight(self.travel);
        (weight.is_finite() && weight > 0.0).then(|| self.offset * weight)
    }
}

/// Which seat writes the offset: the client presents its pose with previous
/// equal to current, the host shifts the previous with the tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OffsetSeat {
    Client,
    Host,
}

/// Seed `entity`'s registry offset so its current and previous values, each
/// added to the transform it rides, draw at the blend's launch point.
pub(crate) fn seed(registry: &mut EntityRegistry, entity: EntityId, blend: &EmergenceBlend) {
    let launch = blend.launch();
    let Ok(previous_pose) = registry.interpolated_transform(entity, 0.0) else {
        return;
    };
    let Ok(current_pose) = registry.interpolated_transform(entity, 1.0) else {
        return;
    };
    let _ = registry.set_emergence_offset(
        entity,
        Some(launch - previous_pose.position),
        launch - current_pose.position,
    );
}

/// Write this frame's offset. The client's previous equals its current; the
/// host's previous is the value its last tick shifted in.
pub(crate) fn write(
    registry: &mut EntityRegistry,
    entity: EntityId,
    seat: OffsetSeat,
    offset: Vec3,
) {
    let previous = match seat {
        OffsetSeat::Client => Some(offset),
        OffsetSeat::Host => None,
    };
    let _ = registry.set_emergence_offset(entity, previous, offset);
}

/// End `entity`'s offset: both values zero. Every end of a shot's blend before
/// it converges calls this; a despawned entity's offset is already zero.
pub(crate) fn end(registry: &mut EntityRegistry, entity: EntityId) {
    if registry.exists(entity) {
        let _ = registry.set_emergence_offset(entity, Some(Vec3::ZERO), Vec3::ZERO);
    }
}

#[cfg(test)]
#[path = "emergence_blend_tests.rs"]
mod tests;
