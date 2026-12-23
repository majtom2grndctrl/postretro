// The space the host says each replicated entity takes up, and the bodies near
// the local pawn that a predicted tick keeps its distance from.
// See: context/lib/movement.md §6 (Body spacing)

use std::collections::HashMap;

use glam::Vec3;
use postretro_entities::Transform;
use postretro_foundation::PlayerMovementComponent;
use postretro_net::wire::{NetworkId, WireSpacedBody};

use super::ClientReplication;
use crate::collision::moving::MoverPoseSource;
use crate::movement::body_spacing::{BodyKind, BodySize, NearBodies, SpacedBody};
use crate::rider_rebase::{PresentedMover, rebase_rider};
use postretro_sim::body_spacing::player_body;

/// Each identity's space from its newest accepted record, the local pawn's
/// included.
#[derive(Debug, Default)]
pub(super) struct TakenUpSpace {
    bodies: HashMap<NetworkId, TakenUp>,
}

#[derive(Debug, Clone, Copy)]
struct TakenUp {
    body: WireSpacedBody,
    /// The server tick of the record that first said so.
    since: u32,
}

impl TakenUp {
    /// Whether a remote drawn at `presented_tick` is drawn taking up space. Until
    /// the render tick reaches [`Self::since`] it is drawn where it stood before,
    /// so a respawned teammate would be solid where they went down.
    fn is_drawn(&self, presented_tick: Option<f64>) -> bool {
        presented_tick.is_none_or(|tick| tick >= f64::from(self.since))
    }
}

impl TakenUpSpace {
    /// Keep what the record of `server_tick` says. Giving up space holds at once,
    /// like the shot rule: a corpse never blocks the way it no longer blocks on
    /// the host.
    pub(super) fn retain(
        &mut self,
        network_id: NetworkId,
        space: Option<WireSpacedBody>,
        server_tick: u32,
        presented_tick: Option<f64>,
    ) {
        let Some(body) = space else {
            self.forget(network_id);
            return;
        };
        // With no render clock everyone is drawn at their newest pose. The clock
        // then starts behind that record, which must not free the body again.
        let since = if presented_tick.is_some() {
            server_tick
        } else {
            0
        };
        self.bodies
            .entry(network_id)
            .and_modify(|taken| taken.body = body)
            .or_insert(TakenUp { body, since });
    }

    pub(super) fn forget(&mut self, network_id: NetworkId) {
        self.bodies.remove(&network_id);
    }

    pub(super) fn clear(&mut self) {
        self.bodies.clear();
    }
}

impl ClientReplication {
    /// The bodies the local pawn, standing at `centre`, keeps its distance from
    /// this predicted tick. Each stands where the last frame drew it, so what
    /// the player presses against is what they see. None while the host says
    /// this pawn takes up no space, or before its first record.
    ///
    /// Read before the pawn moves, with the `movers` its tick will read.
    pub(crate) fn near_bodies(
        &self,
        movers: &dyn MoverPoseSource,
        movement: &PlayerMovementComponent,
        centre: Vec3,
    ) -> NearBodies {
        let own = self
            .local_pawn
            .and_then(|local| Some((local, self.taken_up_space.bodies.get(&local)?.body)));
        let Some((local, own)) = own else {
            return NearBodies::EMPTY;
        };
        let presented_tick = self.presented_tick();
        NearBodies::nearest(
            own.order.into(),
            &player_body(movement, centre),
            self.taken_up_space
                .bodies
                .iter()
                .filter(|(network_id, taken)| {
                    **network_id != local && taken.is_drawn(presented_tick)
                })
                .filter_map(|(network_id, TakenUp { body: space, .. })| {
                    Some((
                        space.order.into(),
                        SpacedBody {
                            centre: self.drawn_position(movers, *network_id)?,
                            size: BodySize {
                                radius: space.radius,
                                reach: space.reach,
                                kind: if space.player {
                                    BodyKind::Player
                                } else {
                                    BodyKind::Npc
                                },
                            },
                            half_extent: space.half_extent,
                        },
                    ))
                }),
        )
    }

    /// Where the last frame drew a remote: the interpolated pose at that frame's
    /// render tick, or the newest pose before the render clock names one. The
    /// registry transform is no substitute; a snapshot apply overwrites it with
    /// the raw newest pose until the next sampling.
    ///
    /// A rider keeps the spot on its mover it is drawn at, but on the mover this
    /// tick reads, where it stood before it stepped: the local pawn has not been
    /// carried along yet either, and a correction still gliding out of a drawn
    /// mover never moves the deck the pawn stands on.
    fn drawn_position(&self, movers: &dyn MoverPoseSource, network_id: NetworkId) -> Option<Vec3> {
        let Some(render_tick) = self.presented_tick() else {
            return self
                .interp
                .newest_transform(network_id)
                .map(|transform| transform.position);
        };
        let pose = self.interp.presented_pose(network_id, render_tick)?;
        let rebased = pose.rider_bracket.and_then(|bracket| {
            rebase_rider(
                &bracket,
                &pose.transform,
                |mover_id, tick| {
                    self.mover_history
                        .authoritative_transform_at_or_before(mover_id, tick)
                },
                |mover_id| {
                    let pose = movers.pose(mover_id)?;
                    Some(PresentedMover {
                        transform: Transform {
                            position: pose.transform.position - pose.tick_delta,
                            rotation: pose.tick_rotation_delta.inverse() * pose.transform.rotation,
                            scale: pose.transform.scale,
                        },
                        // Only its place matters here, not its facing.
                        carry_yaw: false,
                    })
                },
            )
        });
        let transform = rebased.map_or(pose.transform, |rider| rider.transform);
        Some(
            self.interp
                .rider_handoffs
                .borrow()
                .peek(network_id, transform)
                .position,
        )
    }
}
