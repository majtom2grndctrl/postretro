// The client half of a swing on the conditioned harness: it sweeps each tick
// its window is open and declares the tick's new victims.
// See: context/lib/networking.md §Combat authority: FIRE vs HIT

use super::*;
use postretro_foundation::LiveStrike;
use postretro_sim::body_line::BodyLine;
use postretro_sim::weapon::melee::{
    shape::StrikeShape,
    sweep::{AimRay, sweep},
};

mod judged_tick;
mod refused_combo;

struct Swing {
    shot: ShotId,
    pawn: EntityId,
    strike: LiveStrike,
    arc_degrees: f32,
    reach: f32,
    struck: Vec<EntityId>,
}

#[derive(Default)]
pub(super) struct ClientMelee {
    swings: Vec<Swing>,
    /// Keep declarations back in `unsent` instead of sending them.
    hold: bool,
    unsent: Vec<wire::HitDeclaration>,
    /// Every declaration made, in order.
    declared: Vec<wire::HitDeclaration>,
}

impl ClientMelee {
    pub(super) fn begin(&mut self, pawn: EntityId, shot: &weapon::ResolvedWeaponShot) {
        let activation = &shot.activation;
        self.swings.push(Swing {
            shot: activation.shot_id,
            pawn,
            strike: activation.strike.expect("a melee shot is a strike"),
            arc_degrees: activation
                .compiled_strike()
                .expect("a melee shot names its strike")
                .arc_degrees,
            reach: activation.values.range,
            struck: Vec::new(),
        });
    }

    pub(super) fn retract(&mut self, token: ActivationToken) {
        self.swings
            .retain(|swing| swing.shot.activation().token != token);
    }
}

impl Fixture {
    pub(super) fn sweep_swings(&mut self, tick: u32, yaw: f32) {
        let mut declared = Vec::new();
        for swing in &mut self.melee.swings {
            let (first, last) = swing.strike.window();
            if tick.wrapping_sub(first) > last.wrapping_sub(first) {
                continue;
            }
            let registry = self.local.borrow();
            let body = BodyLine::of(&registry, swing.pawn, 0.0).expect("the pawn stands");
            let contacts = sweep(
                &registry,
                &self.zones,
                &crate::collision::moving::CombinedCollisionWorld::static_only(
                    &self.world,
                    crate::collision::MovingBody::Nobody,
                ),
                sim::allegiance::ShotAllegiance::new(
                    &registry,
                    postretro_entities::LiveFriendlyFire::engine_defaults(),
                    sim::allegiance::AllegianceStamp::current(&registry, swing.pawn),
                    None,
                ),
                0.0,
                swing.pawn,
                StrikeShape {
                    body,
                    yaw,
                    arc_degrees: swing.arc_degrees,
                    reach: swing.reach,
                },
                AimRay {
                    origin: body.eye,
                    direction: Vec3::new(-yaw.sin(), 0.0, -yaw.cos()),
                },
                &swing.struck,
            );
            if contacts.is_empty() {
                continue;
            }
            swing
                .struck
                .extend(contacts.iter().map(|contact| contact.target));
            let target = self
                .allocator
                .network_id_for_entity(self.host_actors.target)
                .expect("the target is networked")
                .0;
            declared.push(wire::HitDeclaration {
                shot_id: netcode::wire_convert::shot_id_to_wire(swing.shot),
                client_tick: tick,
                records: contacts
                    .iter()
                    .map(|contact| {
                        assert_eq!(contact.target, self.local_actors.target);
                        wire::HitRecord {
                            target,
                            point: contact.point.to_array(),
                            normal: contact.normal.to_array(),
                            zone: contact.zone.clone(),
                        }
                    })
                    .collect(),
            });
        }
        self.melee.declared.extend(declared.iter().cloned());
        self.melee.unsent.append(&mut declared);
        if !self.melee.hold {
            self.send_swing_declarations();
        }
    }

    fn send_swing_declarations(&mut self) {
        for declaration in std::mem::take(&mut self.melee.unsent) {
            self.client
                .send_input(wire::encode(&wire::ClientMessage::HitDeclaration(
                    declaration,
                )));
        }
    }

    /// Stand both targets at `position` and hold the host's pawn at the origin,
    /// where the client's stands.
    fn stand_target(&mut self, position: Vec3, half_extents: Vec3) {
        self.host_pose = Some(|_| Vec3::ZERO);
        for (registry, target) in [
            (&self.host, self.host_actors.target),
            (&self.local, self.local_actors.target),
        ] {
            let mut registry = registry.borrow_mut();
            let transform = Transform {
                position,
                ..Default::default()
            };
            registry.set_component(target, transform).unwrap();
            let hitbox = Hitbox {
                half_extents,
                offset: Vec3::ZERO,
            };
            registry
                .set_component(target, health(Some(hitbox)))
                .unwrap();
        }
    }

    fn authorized_damages(&self) -> Vec<f32> {
        self.authorized.iter().map(|shot| shot.damage).collect()
    }

    /// The strike index each start carried to the host, in send order.
    fn declared_strikes(&self) -> Vec<(u32, u8)> {
        self.sent
            .iter()
            .filter_map(|command| {
                let start = command.activation.initiation?;
                Some((start.start_tick, command.activation.strike_index))
            })
            .collect()
    }
}

/// The links a pinned melee ordering runs on: the mandated one, and one whose
/// one-way delay is 250 ms with the same jitter and loss.
fn links() -> [LinkConfig; 2] {
    [
        mandated_link(),
        LinkConfig {
            delay: 250,
            ..mandated_link()
        },
    ]
}

fn blade(primary: serde_json::Value) -> WeaponDescriptor {
    serde_json::from_value::<WeaponDescriptor>(json!({
        "damage": 5, "range": 2.0, "resolution": "melee",
        "primary": primary,
        "lowerMs": 0, "raiseMs": 0,
    }))
    .expect("blade parses")
    .validate()
    .expect("blade validates")
}

fn turned(mut command: sim::SimCommand, yaw_degrees: f32) -> sim::SimCommand {
    command.movement.facing_yaw = yaw_degrees.to_radians();
    command
}

fn press() -> sim::SimCommand {
    held(ActivationLane::Primary, true)
}
