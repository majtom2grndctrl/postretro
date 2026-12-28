// The client half of a swing on the conditioned harness: it sweeps each tick
// its window is open and declares the tick's new victims.
// See: context/lib/networking.md §Combat authority: FIRE vs HIT

use super::*;
use crate::client_weapon::TickAim;
use postretro_sim::sim::strike_stage::StrikeWorld;

mod across_ticks;
mod clip_timed;
mod combos;
mod cues;
mod cut_short;
mod judged_tick;
mod late_cancel;
mod quick;
mod refused_combo;
mod shipped;
mod speeds;
mod stalled;
mod teleported;

#[derive(Default)]
pub(super) struct ClientMelee {
    /// Bodies beside the fixture's own target, each `(client's, host's)`.
    bodies: Vec<(EntityId, EntityId)>,
    /// Keep declarations back in `unsent` instead of sending them.
    hold: bool,
    /// Rewrites a declaration as it is made.
    forge: Option<fn(&mut wire::HitDeclaration)>,
    /// The tick a teleport turned the client's pawn in place, and by how much.
    teleport: Option<(u32, f32)>,
    /// The client's own attack speed, in place of its tuning payload's.
    speed: Option<f32>,
    /// The thousandths each start claims on the wire, whatever the client swung at.
    forged_speed: Option<u16>,
    /// The strike index each start claims on the wire, whatever the client swung.
    forged_index: Option<u8>,
    /// The impacts the host presented for declared contacts, by its tick.
    pub(super) host_impacts: Vec<(u32, postretro_entities::WeaponEmission)>,
    /// While the client's stream stalls, what it sent since.
    pub(super) stalled: Option<Vec<Vec<u8>>>,
    unsent: Vec<wire::HitDeclaration>,
    /// Every declaration made, in order.
    declared: Vec<wire::HitDeclaration>,
}

impl ClientMelee {
    /// The turn the client's pawn had taken as it built `tick`'s command, which
    /// a teleport on that tick comes after.
    pub(super) fn teleport_yaw_stamp(&self, tick: u32) -> f32 {
        match self.teleport {
            Some((turned_on, yaw)) if tick > turned_on => yaw,
            _ => 0.0,
        }
    }

    pub(super) fn sent_speed(&self, declared: u16) -> u16 {
        self.forged_speed
            .filter(|_| declared != 0)
            .unwrap_or(declared)
    }

    pub(super) fn sent_index(&self, declared: u8) -> u8 {
        self.forged_index.unwrap_or(declared)
    }
}

impl Fixture {
    /// The speed the client's next start declares.
    pub(super) fn client_attack_speed(&self) -> f32 {
        self.melee.speed.unwrap_or_else(|| {
            self.receive
                .as_ref()
                .map_or(1.0, |receive| receive.endpoint.client_weapon_attack_speed())
        })
    }

    /// Close `tick` as the frame loop does, then sweep it.
    pub(super) fn sweep_swings(&mut self, tick: u32, yaw: f32) {
        let arrival = self.melee.teleport.filter(|&(on, _)| on == tick);
        let yaw = yaw + arrival.map_or(0.0, |(_, turn)| turn);
        let registry = self.local.borrow();
        self.frame.close_tick_aim(
            &registry,
            TickAim {
                pose: crate::PresentedAimPose {
                    position: Vec3::ZERO,
                    yaw,
                    pitch: 0.0,
                },
                teleport: None,
            },
        );
        let world = crate::collision::moving::CombinedCollisionWorld::static_only(
            &self.world,
            crate::collision::MovingBody::Nobody,
        );
        let swung = self.frame.swings.sweep(
            &registry,
            StrikeWorld {
                collision: &world,
                hit_zones: &self.zones,
                friendly_fire: postretro_entities::LiveFriendlyFire::engine_defaults(),
                anim_time: 0.0,
            },
        );
        self.frame.swings.settle(&registry, &mut self.predicted);
        drop(registry);
        for swung in swung {
            {
                let mut registry = self.local.borrow_mut();
                let shooter = postretro_sim::emission::entity_emitter(&registry, swung.pawn);
                let name = postretro_sim::emission::descriptor_name(&registry, swung.weapon);
                let _ = swung.swept.present(&mut registry, &world, &shooter, name);
            }
            let mut declaration = wire::HitDeclaration {
                shot_id: netcode::wire_convert::shot_id_to_wire(swung.shot_id()),
                client_tick: swung.tick,
                records: swung
                    .hits()
                    .into_iter()
                    .map(|hit| wire::HitRecord {
                        target: self.host_network_id(hit.target),
                        point: hit.point.to_array(),
                        normal: hit.normal.to_array(),
                        zone: hit.zone,
                    })
                    .collect(),
            };
            if let Some(forge) = self.melee.forge {
                forge(&mut declaration);
            }
            self.melee.declared.push(declaration.clone());
            self.melee.unsent.push(declaration);
        }
        if !self.melee.hold {
            self.send_swing_declarations();
        }
    }

    fn host_network_id(&self, local: EntityId) -> u32 {
        let host = if local == self.local_actors.target {
            self.host_actors.target
        } else {
            let of = |&&(client, _): &&(EntityId, EntityId)| client == local;
            self.melee.bodies.iter().find(of).expect("a seeded body").1
        };
        self.allocator
            .network_id_for_entity(host)
            .expect("the body is networked")
            .0
    }

    /// Hold back whatever the client sends from here on, as a host hitch or a
    /// congested link does. Nothing is lost.
    fn stall_uplink(&mut self) {
        self.melee.stalled.get_or_insert_default();
    }

    /// Let all of it go at once.
    fn end_stall(&mut self) {
        for packet in self.melee.stalled.take().into_iter().flatten() {
            self.up.enqueue(packet);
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

    /// Stand one more body on each peer. Returns the host's.
    fn add_body(&mut self, client_at: Vec3, host_at: Vec3) -> EntityId {
        let spawn = |registry: &RefCell<EntityRegistry>, position| {
            let mut registry = registry.borrow_mut();
            let body = registry.spawn(Transform {
                position,
                ..Default::default()
            });
            let hitbox = Hitbox {
                half_extents: Vec3::splat(0.1),
                offset: Vec3::ZERO,
            };
            registry.set_component(body, health(Some(hitbox))).unwrap();
            body
        };
        let client = spawn(&self.local, client_at);
        let host = spawn(&self.host, host_at);
        self.allocator.stamp(host);
        self.melee.bodies.push((client, host));
        host
    }

    fn hurt(&self, host_body: EntityId) -> f32 {
        TARGET_HP
            - self
                .host
                .borrow()
                .get_component::<HealthComponent>(host_body)
                .unwrap()
                .current
    }

    /// Declare the host's `body` struck at `point` on `tick` of `start`'s
    /// swing, whatever the client swept.
    fn declare_struck(&mut self, start: ActivationToken, tick: u32, body: EntityId, point: Vec3) {
        let target = self.allocator.network_id_for_entity(body).unwrap().0;
        self.client
            .send_input(wire::encode(&wire::ClientMessage::HitDeclaration(
                wire::HitDeclaration {
                    shot_id: netcode::wire_convert::shot_id_to_wire(self.shot_id(start, 0)),
                    client_tick: tick,
                    records: vec![wire::HitRecord {
                        target,
                        point: point.to_array(),
                        normal: [0.0, 0.0, 1.0],
                        zone: None,
                    }],
                },
            )));
    }

    /// Whether the host's next resolution is `client_tick`'s.
    fn about_to_resolve(&self, client_tick: u32) -> bool {
        self.queues.resolved_cursor_for_test(CLIENT) == Some(client_tick.wrapping_sub(1))
    }

    /// The window the host judges `start`'s swing by.
    fn host_window(&self, start: ActivationToken) -> (u32, u32) {
        self.authorized
            .iter()
            .find(|shot| shot.shot_id.activation().token == start)
            .and_then(|shot| shot.melee.as_ref())
            .expect("the host authorized the swing")
            .window
    }

    /// The strike the client's weapon runs.
    #[track_caller]
    fn client_strike(&self) -> postretro_foundation::LiveStrike {
        let registry = self.local.borrow();
        let (_, weapon) = crate::local_active_wieldable(&registry).unwrap();
        registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .state
            .activation_cursor()
            .and_then(|cursor| cursor.strike)
            .expect("the client swings")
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

/// Put `weapon` in the slot named `slot` of a switch fixture's descriptors.
fn arm(
    descriptors: &mut [postretro_entities::EntityTypeDescriptor],
    slot: &str,
    weapon: WeaponDescriptor,
) {
    let held = descriptors
        .iter_mut()
        .find(|kind| kind.canonical_name.as_deref() == Some(slot));
    held.expect("the fixture names the slot").weapon = Some(weapon);
}

/// A point at the pawn's height, `degrees` to its left.
fn at(degrees: f32, distance: f32) -> Vec3 {
    let bearing = degrees.to_radians();
    Vec3::new(-bearing.sin() * distance, 0.0, -bearing.cos() * distance)
}

/// The host tick `client_tick` resolved on, once it has.
fn resolved_on(fixture: &Fixture, client_tick: u32) -> Option<u32> {
    fixture
        .playout
        .iter()
        .find(|&&(_, tick, _)| tick == client_tick)
        .map(|&(host_tick, _, _)| host_tick)
}

fn primary(tick: u32) -> ActivationToken {
    token(tick, ActivationLane::Primary)
}

fn turned(mut command: sim::SimCommand, yaw_degrees: f32) -> sim::SimCommand {
    command.movement.facing_yaw = yaw_degrees.to_radians();
    command
}

fn press() -> sim::SimCommand {
    held(ActivationLane::Primary, true)
}
