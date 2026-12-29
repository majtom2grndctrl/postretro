// A client's swing in progress on the host, and what the host settles of it: the
// client's commands and declarations cross the codec, and the verdicts reach it.
// See: context/lib/networking.md §Combat authority: FIRE vs HIT

use super::*;

pub(super) const CLIENT: u64 = 7;
/// The first and last client tick the strike's window is open on.
pub(super) const FIRST: u32 = 20;
pub(super) const LAST: u32 = 24;
pub(super) const REACH: f32 = 4.0;
pub(super) const ARC: f32 = 90.0;
pub(super) const DAMAGE: f32 = 10.0;
/// The yaw that faces +X, where the target stands.
pub(super) const AHEAD: f32 = -FRAC_PI_2;
/// The pawn's eye is at this height; its feet are below the origin.
pub(super) const EYE: f32 = 0.5;

/// `distance` from the body, `degrees` off +X, level with the eye.
pub(super) fn at(distance: f32, degrees: f32) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Vec3::new(distance * cos, EYE, distance * sin)
}

/// What the host did since the last look.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Settled {
    /// Whether each verdict sent accepted a hit.
    pub(super) verdicts: Vec<bool>,
    /// The bodies whose impact policies ran, in order.
    pub(super) policies: Vec<EntityId>,
    /// The bodies each `impact` event names.
    pub(super) events: Vec<Vec<EntityId>>,
    /// The contacts whose body has a name, and that name.
    pub(super) named: Vec<(ContactHit, String)>,
}

/// A client's swing in progress on the host, over [`HitIngestFixture`]'s pawn
/// and target.
pub(super) struct Rig {
    pub(super) f: HitIngestFixture,
    pub(super) queues: HostCommandQueues,
    pub(super) pending: PendingHitDeclarations,
    pub(super) server: NetServer,
    pub(super) client: NetClient,
    pub(super) host_tick: u32,
    pub(super) next_command: u32,
    /// The yaw each command carries.
    pub(super) yaw_at: fn(u32) -> f32,
    /// A command that never arrives.
    pub(super) lost: Option<u32>,
    /// What every hit's policies do.
    pub(super) on_hit: fn(&mut EntityRegistry),
    pub(super) settled: Settled,
}

impl Rig {
    pub(super) fn new() -> Self {
        let mut f = HitIngestFixture::new(CollisionWorld::new());
        let mut queues = HostCommandQueues::new();
        let program = ActivationProgram::new(vec![ActivationStep::Shot], None, 18).unwrap();
        let host_tick = 100;
        assert!(queues.activations.accept(
            CLIENT,
            f.shot_id.activation(),
            f.weapon,
            &program,
            host_tick,
        ));
        queues.activations.settle_shot(CLIENT, f.shot_id, true);
        let shot = f.shot_mut();
        shot.damage = DAMAGE;
        shot.range = REACH;
        shot.knockback = Some(KnockbackDescriptor {
            speed: 6.0,
            upward_bias: 0.0,
            direction: None,
        });
        shot.melee = Some(MeleeShot {
            arc_degrees: ARC,
            base_tick: shot.shot_id.start_tick,
            window: (FIRST, LAST),
            judged: None,
            struck: Vec::new(),
            answered: false,
            closed_tick: None,
        });
        let (server, client) = hit_refusal_link();
        let target = f.target;
        let mut rig = Self {
            f,
            queues,
            pending: PendingHitDeclarations::new(),
            server,
            client,
            host_tick,
            next_command: 14,
            yaw_at: |_| AHEAD,
            lost: None,
            on_hit: |_| {},
            settled: Settled::default(),
        };
        rig.pushable(target);
        rig.run_strike(rig.f.shot_id.start_tick, ActivationLane::Primary);
        rig
    }

    pub(super) fn pushable(&mut self, body: EntityId) {
        self.f
            .registry
            .set_component(body, AgentComponent::new(0.3, 1.8, 0.3, 4.0))
            .unwrap();
    }

    /// Another body the swing may hit, and its network id.
    pub(super) fn bystander(&mut self, position: Vec3) -> (EntityId, u32) {
        let body = self.f.spawn_splash_target(position);
        self.pushable(body);
        (body, self.f.allocator.stamp(body).0)
    }

    /// Have the weapon run the strike a start on `start_tick` and `lane` began.
    pub(super) fn run_strike(&mut self, start_tick: u32, lane: ActivationLane) {
        self.set_weapon_state(WieldableState::Executing(ActivationCursor {
            token: ActivationToken { start_tick, lane },
            pawn: self.f.shot_id.pawn,
            accepted_tick: start_tick,
            last_real_tick: start_tick,
            last_advanced_tick: None,
            phase: ActivationPhase::Swinging,
            step: 0,
            ordinal: 0,
            due_tick: LAST,
            charge: 0.0,
            mode: None,
            strike: None,
        }));
    }

    pub(super) fn set_weapon_state(&mut self, state: WieldableState) {
        let mut weapon = self
            .f
            .registry
            .get_component::<WeaponComponent>(self.f.weapon)
            .unwrap()
            .clone();
        weapon.state = state;
        self.f
            .registry
            .set_component(self.f.weapon, weapon)
            .unwrap();
    }

    /// One host tick on which the client's next command arrives.
    pub(super) fn step(&mut self) {
        let tick = self.next_command;
        self.next_command += 1;
        if self.lost != Some(tick) {
            assert!(
                self.queues
                    .ingest(CLIENT, &command(tick, (self.yaw_at)(tick), 0.0))
            );
        }
        self.stall();
    }

    /// One host tick on which no command arrives.
    pub(super) fn stall(&mut self) {
        self.host_tick += 1;
        self.queues.resolve_tick(CLIENT);
        self.judge();
    }

    /// Run until the host has resolved client tick `tick`.
    pub(super) fn play_to(&mut self, tick: u32) {
        while !self.queues.has_reached(CLIENT, tick) {
            self.step();
        }
    }

    pub(super) fn declare(&mut self, client_tick: u32, records: Vec<wire::HitRecord>) {
        let sent = wire::ClientMessage::HitDeclaration(wire::HitDeclaration {
            client_tick,
            ..self.f.declaration(records)
        });
        let Ok(wire::ClientMessage::HitDeclaration(received)) = wire::decode(&wire::encode(&sent))
        else {
            panic!("a declaration crosses the codec");
        };
        assert!(self.pending.push_at(CLIENT, received, self.host_tick));
    }

    pub(super) fn contact(&self, target: u32, point: Vec3) -> wire::HitRecord {
        wire::HitRecord {
            target,
            ..self.f.record(point, None)
        }
    }

    pub(super) fn target_contact(&self, point: Vec3) -> wire::HitRecord {
        self.contact(self.f.target_net.0, point)
    }

    /// The host's intake for the tick it just simulated.
    pub(super) fn judge(&mut self) {
        let Settled {
            policies,
            events,
            named,
            ..
        } = &mut self.settled;
        let on_hit = self.on_hit;
        host_flush_pending_hit_declarations(
            &mut self.server,
            &mut self.f.registry,
            LiveFriendlyFire::with_empty_overlay(&self.f.factions),
            &collision::moving::CombinedCollisionWorld::static_only(
                &self.f.collision_world,
                collision::MovingBody::Nobody,
            ),
            &self.f.allocator,
            &self.f.owners,
            &self.queues,
            &mut self.f.open_shots,
            &mut self.pending,
            self.host_tick,
            |registry| {
                let hits = registry.take_impact_dispatches();
                policies.extend(hits.iter().map(|hit| hit.target));
                on_hit(registry);
            },
            |_, _, _| panic!("a strike presents no projectile"),
            |event| {
                let emission::Emitter::Contacts(contacts) = event.emitter else {
                    panic!("an impact comes from its contacts");
                };
                named.extend(contacts.iter().filter_map(|contact| {
                    let name = contact.body.as_ref()?.to_string();
                    Some((contact.hit, name))
                }));
                events.push(
                    contacts
                        .iter()
                        .filter_map(|contact| match contact.hit {
                            ContactHit::Entity(body) => Some(body),
                            ContactHit::AbsentBody(_) | ContactHit::World => None,
                        })
                        .collect(),
                );
            },
        );
        for packet in self.server.packets_to_send(CLIENT) {
            self.client.process_packet(&packet);
        }
        let mut clock = ClientTimeSync::new();
        for fact in client_drive_time_sync(&mut self.client, &mut clock, 0) {
            let ClientShotFact::Verdict(verdict) = fact else {
                panic!("the strike's start was authorized: {fact:?}");
            };
            assert!(verdict.accept);
            assert_eq!(
                verdict.shot_id,
                crate::wire_convert::shot_id_to_wire(self.f.shot_id)
            );
            self.settled.verdicts.push(verdict.hit_accepted);
        }
    }

    pub(super) fn settled(&mut self) -> Settled {
        std::mem::take(&mut self.settled)
    }

    pub(super) fn health(&self, body: EntityId) -> HealthComponent {
        self.f
            .registry
            .get_component::<HealthComponent>(body)
            .unwrap()
            .clone()
    }

    pub(super) fn hurt(&self, body: EntityId) -> f32 {
        let health = self.health(body);
        health.max - health.current
    }

    pub(super) fn push(&self, body: EntityId) -> Vec3 {
        self.f
            .registry
            .get_component::<AgentComponent>(body)
            .unwrap()
            .knockback_velocity
    }

    pub(super) fn window(&mut self) -> (u32, u32) {
        self.f.shot_mut().melee.as_ref().unwrap().window
    }

    pub(super) fn shot_is_open(&self) -> bool {
        self.f.open_shots.get(self.f.shot_id).is_some()
    }
}
