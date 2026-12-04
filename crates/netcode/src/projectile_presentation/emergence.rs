// A client's projectile on the host seat: its blend from the shooter's drawn
// launch point onto the host's straight-line flight, kept on that flight.
// See: context/lib/networking.md §Host-side remote-pawn presentation

use glam::Vec3;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_net::wire::NetworkId;

use super::{HostProjectilePresentations, PresentationFlight};
use crate::NetworkIdAllocator;
use crate::emergence_blend::{self, EmergenceBlend, LaunchShooter, OffsetSeat};
use crate::host_presentation::{PRESENTATION_DELAY_TICKS, presentation_target_tick};
use crate::interpolation::RemoteInterpolationBuffer;

/// A straight-line flight's emergence blend on the host seat.
#[derive(Debug, Clone, Copy)]
pub(super) enum HostEmergence {
    /// Not yet drawn by a frame pass. `fire_tick` is the in-tick counter the
    /// flight spawned on, the shooter's buffered tick at its fire.
    Unseeded {
        fire_tick: u32,
    },
    Active(EmergenceBlend),
    /// No blend, or one that ended.
    Done,
}

impl HostEmergence {
    pub(super) fn spawned(spawn_tick: u32) -> Self {
        Self::Unseeded {
            fire_tick: spawn_tick.wrapping_sub(1),
        }
    }

    /// End this flight's blend: it stopped drawing. Both offset values zero,
    /// including the previous one a converged blend left for its last tick.
    pub(super) fn end(&mut self, registry: &mut EntityRegistry, id: EntityId) {
        emergence_blend::end(registry, id);
        *self = Self::Done;
    }
}

/// The flight a blend converges onto: its direction and speed, the plane its
/// path ends at, and a contact noted before the seed.
struct Course {
    direction: Vec3,
    speed: f32,
    path_end: Option<Vec3>,
    contact: Option<Vec3>,
}

/// Where the shooter is drawn on the host seat this frame.
struct DrawnShooter<'a> {
    buffer: &'a RemoteInterpolationBuffer,
    allocator: &'a NetworkIdAllocator,
    target_tick: f64,
}

impl HostProjectilePresentations {
    /// Seed each client shot's blend on its first drawn frame and advance the
    /// running ones. Runs in the frame pass after `present_client_pawns`, so the
    /// shooter's pose, eye height and aim are the delayed ones drawn this frame,
    /// never the authoritative pose the tick ran on.
    pub(crate) fn seed_emergence_offsets(
        &mut self,
        registry: &mut EntityRegistry,
        allocator: &NetworkIdAllocator,
        buffer: &RemoteInterpolationBuffer,
        current_tick: u32,
        alpha: f32,
        launch_point: &mut dyn FnMut(&EntityRegistry, LaunchShooter) -> Option<Vec3>,
    ) {
        let drawn = DrawnShooter {
            buffer,
            allocator,
            target_tick: presentation_target_tick(current_tick, alpha, PRESENTATION_DELAY_TICKS),
        };
        for (&id, flight) in &mut self.flights {
            let PresentationFlight::StraightLine {
                shot_id,
                direction,
                speed,
                path_end,
                path_finished,
                contact_point,
                marched,
                emergence,
                ..
            } = flight
            else {
                continue;
            };
            // A marched flight stops drawing the frame its contact is found, so
            // no drawn frame has a known contact to collapse toward.
            let contact = contact_point.filter(|_| !*marched);
            *emergence = match *emergence {
                // A flight already standing at its end has no travel left to
                // converge over.
                HostEmergence::Unseeded { .. } if *path_finished => HostEmergence::Done,
                HostEmergence::Unseeded { fire_tick } => drawn
                    .seed(
                        registry,
                        id,
                        NetworkId(shot_id.pawn),
                        fire_tick,
                        Course {
                            direction: *direction,
                            speed: *speed,
                            path_end: *path_end,
                            contact,
                        },
                        launch_point,
                    )
                    .map_or(HostEmergence::Done, HostEmergence::Active),
                HostEmergence::Active(mut blend) => {
                    advance(registry, id, &mut blend, contact, *path_finished)
                }
                HostEmergence::Done => continue,
            };
        }
    }
}

impl DrawnShooter<'_> {
    fn seed(
        &self,
        registry: &mut EntityRegistry,
        id: EntityId,
        shooter_id: NetworkId,
        fire_tick: u32,
        course: Course,
        launch_point: &mut dyn FnMut(&EntityRegistry, LaunchShooter) -> Option<Vec3>,
    ) -> Option<EmergenceBlend> {
        let Course {
            direction,
            speed,
            path_end,
            contact,
        } = course;
        if !registry.presentation().draws(id) {
            return None;
        }
        let shooter = self.allocator.entity_for_network_id(shooter_id)?;
        if !registry.presentation().draws(shooter) {
            return None;
        }
        let pose = self.buffer.presented_pose(shooter_id, self.target_tick)?;
        let eye_height = pose.eye_height.filter(|height| height.is_finite())?;
        let drawn_generation = self
            .buffer
            .teleport_generation_at_or_before(shooter_id, pose.state_tick.floor() as u32);
        let fire_generation = self
            .buffer
            .teleport_generation_at_or_before(shooter_id, fire_tick);
        if drawn_generation != fire_generation {
            return None;
        }
        let s0 = registry.get_component::<Transform>(id).ok()?.position;
        let launch = launch_point(
            registry,
            LaunchShooter {
                entity: shooter,
                eye_height,
            },
        )?;
        let mut blend = EmergenceBlend::plan(launch, s0, direction, speed)?;
        // The flight stays drawn at its path end while its shot is retained,
        // so the offset reaches zero there, as at a contact known before the
        // seed (O62).
        if let Some(end) = path_end {
            blend.collapse_onto_path_end(blend.plane_travel(end, direction));
        }
        let plane = contact.map(|point| blend.plane_travel(point, direction));
        blend.advance(s0, plane)?;
        emergence_blend::seed(registry, id, &blend);
        Some(blend)
    }
}

/// One frame of a running blend, read from the flight's raw pose. On
/// convergence the current offset zeroes and the previous one keeps what the
/// tick shifted in, so a blended body finishes its last tick smoothly. A
/// finished path converges too: its travel has stopped, and a flight frozen
/// short of its path end (a refused or dropped march) would otherwise hold its
/// offset while it stays drawn awaiting acknowledgement.
fn advance(
    registry: &mut EntityRegistry,
    id: EntityId,
    blend: &mut EmergenceBlend,
    contact: Option<Vec3>,
    path_finished: bool,
) -> HostEmergence {
    let Ok(pose) = registry.get_component::<Transform>(id) else {
        return HostEmergence::Done;
    };
    let pose = pose.position;
    let plane = contact.map(|point| blend.plane_travel(point, blend.direction()));
    match blend.advance(pose, plane).filter(|_| !path_finished) {
        Some(offset) => {
            emergence_blend::write(registry, id, OffsetSeat::Host, offset);
            HostEmergence::Active(*blend)
        }
        None => {
            emergence_blend::write(registry, id, OffsetSeat::Host, Vec3::ZERO);
            HostEmergence::Done
        }
    }
}
