// See: context/lib/entity_model.md §4, §5 · context/lib/networking.md
//! Host activation admission and reliable settlement around the shared machine.

use crate::{App, netcode, sim};
#[cfg(test)]
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, EntityRegistry};
use postretro_foundation::{
    ActivatedWeapon, ActivationId, ActivationToken, activation_duration_ticks, activation_ticks_ms,
};
use postretro_net::transport::NetServer;
use postretro_net::wire;

mod finished_strikes;
mod start_guard;
pub(super) use start_guard::guard_initiation;

#[cfg(test)]
mod conditioned_tests;
// Both suites share the conditioned presentation fixture by `include!`, so
// each leaves some fixture items unused.
#[cfg(test)]
#[allow(dead_code, unused_imports)]
mod presentation_conditioned_tests;
#[cfg(test)]
#[allow(dead_code, unused_imports)]
mod wait_tail_loopback_tests;

fn wire_token(token: ActivationToken) -> wire::WireActivationToken {
    wire::WireActivationToken {
        start_tick: token.start_tick,
        lane: token.lane as u8,
    }
}

fn recovery_ticks(registry: &EntityRegistry, weapon: EntityId) -> u32 {
    registry
        .get_component::<WeaponComponent>(weapon)
        .map_or(0, |component| {
            activation_duration_ticks(component.cooldown_remaining_ms)
        })
}

/// Whether the execution `id` binds may continue: its pawn is fire-eligible,
/// still holds the weapon, and the weapon still runs it. Declared life-state
/// profiles decide fire eligibility; undeclared pawns fall back to HP. The
/// vault gate is checked separately for each command tick.
fn binding_is_live(
    registry: &EntityRegistry,
    pawn: EntityId,
    id: ActivationId,
    weapon: EntityId,
) -> bool {
    postretro_sim::weapon::pawn_gate::pawn_can_fire(registry, pawn)
        && registry
            .get_component::<Inventory>(pawn)
            .is_ok_and(|inventory| inventory.carries(weapon))
        && registry
            .get_component::<WeaponComponent>(weapon)
            .is_ok_and(|component| {
                component
                    .state
                    .activation_cursor()
                    .is_some_and(|cursor| cursor.token == id.token && cursor.pawn == id.pawn)
            })
}

/// Run before the next command, so a replaced/dropped/dead execution cannot
/// prevent a later initiation or retain unissued authorized ordinals.
///
/// `fire_blocked`: the gate [`stamp_start_fire_gate`] recorded for the
/// command's tick. A pawn that starts that tick with fire blocked, as a vault
/// does, stops what its client began before it, as the client stopped it,
/// except a charge whose action the vault does not interrupt and that was not
/// released before the tick: the client kept charging it, so it runs on and
/// fires at the release the client held past the vault. Each stopped
/// execution stops where its own clock reaches the tick, not at the host's
/// delivery of it (`HostCommandQueues::close_start_fire_gate`); one already
/// there stops now. What a strike already finished still leaves, its open chain
/// and the swing it shows, ends at the tick of any cut its client made, this one
/// included. A declared pawn can keep
/// firing at zero HP when its life state permits it; an undeclared pawn's zero
/// HP makes it ineligible.
pub(super) fn observe_lifecycle(
    registry: &mut EntityRegistry,
    allocator: &mut netcode::NetworkIdAllocator,
    queues: &mut netcode::HostCommandQueues,
    server: &mut NetServer,
    resolved: &netcode::ResolvedPawnCommand,
    fire_blocked: bool,
    tick: u32,
) {
    let (client, pawn) = (resolved.client_id, resolved.pawn);
    let gate_reached = if fire_blocked {
        queues.close_start_fire_gate(client, resolved.client_tick)
    } else {
        Default::default()
    };
    for runs in ActivatedWeapon::ALL {
        let Some((id, weapon)) = queues.activations.live_binding(client, runs) else {
            continue;
        };
        if !gate_reached.contains(id.token) && binding_is_live(registry, pawn, id, weapon) {
            continue;
        }
        let recovery_ticks = recovery_ticks(registry, weapon);
        if let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
            && component
                .state
                .activation_cursor()
                .is_some_and(|cursor| cursor.token == id.token)
        {
            component.cancel_activation();
        }
        queues.activations.terminal(client, id, tick);
        queues.activation_terminal(client, id.token);
        netcode::send_activation_outcome(
            server,
            client,
            wire::ActivationOutcome::Cancelled {
                token: wire_token(id.token),
                weapon: allocator.stamp(weapon),
                recovery_ticks,
            },
        );
    }
    finished_strikes::end_finished_strikes_at_client_cuts(registry, queues, client, pawn);
}

/// Record the shooter's fire gate as this resolved command's tick starts,
/// before its movement runs, and stamp the client's starts due by that tick
/// with the gate of each one's own tick. A start delivered later is judged by
/// its stamp, not by its pawn at delivery; one that arrives after its tick
/// resolved reads the gate recorded then. Returns the gate recorded for the
/// command's tick, for [`observe_lifecycle`]: the first resolution's, when a
/// frontier hold resolves the tick again after a host-only movement step.
/// Run first for each resolved command.
pub(super) fn stamp_start_fire_gate(
    registry: &EntityRegistry,
    queues: &mut netcode::HostCommandQueues,
    resolved: &netcode::ResolvedPawnCommand,
) -> bool {
    queues.stamp_start_fire_gate(
        resolved.client_id,
        resolved.client_tick,
        postretro_sim::weapon::pawn_gate::pawn_fire_blocked(registry, resolved.pawn),
        postretro_sim::weapon::pawn_gate::VaultSparedCharges::of_pawn(registry, resolved.pawn),
    )
}

/// After the simulation tick, a weapon that left its client's inventory loses
/// that client's cadence record. Its own cooldown is raised to whatever recovery
/// the record's credit still owes, never lowered, so no later holder, that
/// client included, fires ahead of one recovery after its last credited
/// execution. Cooldown only counts down while a holder ticks the weapon.
pub(super) fn release_departed_weapons(
    registry: &mut EntityRegistry,
    queues: &mut netcode::HostCommandQueues,
    owners: &netcode::MovementOwners,
) {
    for (weapon, owed_ticks) in queues.release_departed_cadence(registry, owners) {
        if let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        {
            component.cooldown_remaining_ms = component
                .cooldown_remaining_ms
                .max(activation_ticks_ms(owed_ticks));
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostActivationFact {
    Outcome(wire::ActivationOutcome),
    ShotVerdict {
        shot_id: postretro_foundation::ShotId,
        accept: bool,
        hit_accepted: bool,
    },
}

/// Consume the shared machine's immutable decision, without reading a weapon
/// component that may have been replaced since the simulation stage.
fn record_activation_progress(
    allocator: &mut netcode::NetworkIdAllocator,
    queues: &mut netcode::HostCommandQueues,
    progress: &sim::RemoteActivationProgress,
    mut publish: impl FnMut(HostActivationFact),
) {
    let client = progress.owner_client_id;
    if progress.reload_press_cut {
        queues.reload_press_cut(client);
    }
    let Some(pawn) = allocator
        .network_id_for_entity(progress.pawn)
        .map(|id| id.0)
    else {
        return;
    };
    let advance = &progress.advance;
    let weapon = allocator.stamp(progress.weapon);
    let recovery_ticks = activation_duration_ticks(progress.recovery_ms);
    if let Some(token) = advance.initiated {
        let accepted = advance.program.as_ref().is_some_and(|program| {
            queues.activations.accept(
                client,
                ActivationId { pawn, token },
                progress.weapon,
                &program.timing,
                progress.tick,
            )
        });
        debug_assert!(
            accepted,
            "guarded successful machine initiation must admit its ledger binding"
        );
        if accepted {
            queues.activation_admitted(
                client,
                token,
                advance
                    .program
                    .as_ref()
                    .is_some_and(|program| program.timing.charge.is_some()),
            );
            publish(HostActivationFact::Outcome(
                wire::ActivationOutcome::InitiationAccepted {
                    token: wire_token(token),
                    weapon,
                    host_tick: netcode::stamp_of_running_tick(progress.tick),
                },
            ));
        }
    }
    if let Some(token) = advance.rejected {
        queues
            .activations
            .terminal(client, ActivationId { pawn, token }, progress.tick);
        queues.activation_terminal(client, token);
        publish(HostActivationFact::Outcome(
            wire::ActivationOutcome::InitiationRejected {
                token: wire_token(token),
                recovery_ticks,
            },
        ));
    }
    if let Some(charge) = advance.execution_charge {
        let token = advance
            .initiated
            .or_else(|| advance.attempted.map(|shot| shot.activation().token))
            .or_else(|| {
                ActivatedWeapon::ALL
                    .into_iter()
                    .filter_map(|runs| queues.activations.live_binding(client, runs))
                    .find(|(_, bound)| *bound == progress.weapon)
                    .map(|(id, _)| id.token)
            });
        if let Some(token) = token {
            if let Some(program) = advance.program.as_ref() {
                queues
                    .activations
                    .execution(client, token, &program.timing, progress.tick);
            }
            publish(HostActivationFact::Outcome(
                wire::ActivationOutcome::ExecutionAccepted {
                    token: wire_token(token),
                    weapon,
                    charge_millionths: (charge.clamp(0.0, 1.0) * 1_000_000.0).round() as u32,
                    recovery_ticks,
                },
            ));
        }
    }
    if let Some(shot) = advance.attempted
        && advance
            .authorization
            .is_some_and(|verdict| verdict != crate::weapon::WeaponFireAuthorization::Rejected)
    {
        // The machine restarts recovery for every shot it does not reject.
        queues.activation_recovery_began(
            client,
            shot.activation().token,
            progress.weapon,
            recovery_ticks,
            advance
                .shot
                .as_ref()
                .and_then(|shot| shot.strike?.ticks.chain)
                .map(|chain| chain.opens),
            advance
                .program
                .as_ref()
                .is_some_and(|program| program.timing.charge.is_some()),
        );
    }
    if let Some(shot) = advance.attempted {
        let authorized = advance.shot.is_some();
        queues.activations.settle_shot(client, shot, authorized);
        if !authorized {
            publish(HostActivationFact::ShotVerdict {
                shot_id: shot,
                accept: false,
                hit_accepted: false,
            });
        }
    }
    if let Some((token, reason)) = advance.terminal {
        queues
            .activations
            .terminal(client, ActivationId { pawn, token }, progress.tick);
        queues.activation_terminal(client, token);
        let outcome =
            if reason == postretro_combat_model::activation::ActivationTermination::Completed {
                queues.activation_ran_out(client, token);
                wire::ActivationOutcome::Completed {
                    token: wire_token(token),
                    weapon,
                    recovery_ticks,
                }
            } else {
                wire::ActivationOutcome::Cancelled {
                    token: wire_token(token),
                    weapon,
                    recovery_ticks,
                }
            };
        publish(HostActivationFact::Outcome(outcome));
    }
}

impl App {
    pub(crate) fn host_record_activation_progress(
        &mut self,
        progress: &[sim::RemoteActivationProgress],
    ) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let registry = session.scripting.script_ctx.registry.clone();
        let Some(netcode::NetEndpoint::Host {
            allocator,
            command_queues,
            server,
            owners,
            ..
        }) = session.net_endpoint.as_mut()
        else {
            return;
        };
        for progress in progress {
            record_activation_progress(allocator, command_queues, progress, |fact| match fact {
                HostActivationFact::Outcome(outcome) => {
                    netcode::send_activation_outcome(server, progress.owner_client_id, outcome)
                }
                HostActivationFact::ShotVerdict {
                    shot_id,
                    accept,
                    hit_accepted,
                } => netcode::send_shot_verdict(
                    server,
                    progress.owner_client_id,
                    shot_id,
                    accept,
                    hit_accepted,
                ),
            });
        }
        release_departed_weapons(&mut registry.borrow_mut(), command_queues, owners);
    }
}

#[cfg(test)]
mod tests {
    use super::start_guard::{Shooter, action_charges, refused_start_weapon, start_aim};
    use super::*;
    use crate::weapon::execution::{
        ActivationCommand, WeaponActivationAdvance, advance_weapon_activation,
    };
    use netcode::activation_ledger::OrdinalStatus;
    use postretro_entities::Transform;
    use postretro_entities::components::wieldable_state::WieldableState;
    use postretro_foundation::{
        ActivationCursor, ActivationInput, ActivationLane, ActivationPhase, ActivationRelease,
        ShotId, WeaponDescriptor,
    };
    use serde_json::{Value, json};

    struct ExecutionFixture {
        registry: EntityRegistry,
        allocator: netcode::NetworkIdAllocator,
        queues: netcode::HostCommandQueues,
        pawn: EntityId,
        weapon: EntityId,
        token: ActivationToken,
        facts: Vec<HostActivationFact>,
        attempts: Vec<ShotId>,
    }

    fn action(shots: usize) -> Value {
        let mut steps = Vec::new();
        for ordinal in 0..shots {
            if ordinal > 0 {
                steps.push(json!({ "kind": "wait", "durationMs": 16 }));
            }
            steps.push(json!({ "kind": "shot" }));
        }
        json!({ "trigger": "press", "recoveryMs": 300, "steps": steps })
    }

    fn ammo(magazine: u32) -> Value {
        json!({
            "resource": { "kind": "resource", "name": "rounds" },
            "magazine": magazine,
            "reserve": 0,
        })
    }

    // O25: a selection press this command delivers applies before the start
    // decision, so whether a start charges is judged in the pressed mode, not
    // the mode applied before it; a number the weapon does not list leaves the
    // applied mode deciding.
    #[test]
    fn host_start_aim_follows_the_modes_charge() {
        let mut descriptor: WeaponDescriptor = serde_json::from_value(json!({
            "damage": 10, "range": 100, "resolution": "hitscan", "primary": action(1),
            "modes": [
                { "name": "semi" },
                { "name": "charged", "primary": {
                    "trigger": "press", "recoveryMs": 300,
                    "charge": { "minMs": 100, "fullMs": 500 },
                    "steps": [{ "kind": "shot" }],
                } },
            ],
        }))
        .unwrap();
        let mut numbers = postretro_foundation::AttackModeNumbers::default();
        numbers.intern("charged");
        numbers.stamp(&mut descriptor);
        let weapon = WeaponComponent::from_descriptor_with_canonical(
            &descriptor.validate().unwrap(),
            Some("modal"),
        );
        let charged = weapon.attack_modes[1].number;
        let mut registry = EntityRegistry::new();
        let id = registry.spawn(Transform::default());
        registry.set_component(id, weapon).unwrap();
        let press =
            |mode| Some(postretro_sim::weapon::mode_selection::AttackModePress { tick: 1, mode });

        assert!(!action_charges(
            &registry,
            id,
            ActivationLane::Primary,
            None
        ));
        assert!(action_charges(
            &registry,
            id,
            ActivationLane::Primary,
            press(charged)
        ));
        assert!(
            !action_charges(&registry, id, ActivationLane::Primary, press(charged + 40)),
            "an unlisted number leaves the applied mode deciding"
        );
    }

    impl ExecutionFixture {
        fn new(secondary: Value, ammo: Value) -> Self {
            let descriptor: WeaponDescriptor = serde_json::from_value(json!({
                "damage": 10, "range": 100, "resolution": "hitscan",
                "primary": action(1), "secondary": secondary, "ammo": ammo,
            }))
            .unwrap();
            let mut registry = EntityRegistry::new();
            let pawn = registry.spawn(Transform::default());
            let weapon = registry.spawn(Transform::default());
            registry
                .set_component(
                    weapon,
                    WeaponComponent::from_descriptor_with_canonical(
                        &descriptor.validate().unwrap(),
                        Some("host-outcomes"),
                    ),
                )
                .unwrap();
            let mut inventory = Inventory::default();
            inventory.wieldables[0] = Some(weapon);
            registry.set_component(pawn, inventory).unwrap();
            let mut allocator = netcode::NetworkIdAllocator::for_test();
            allocator.stamp(pawn);
            Self {
                registry,
                allocator,
                queues: Default::default(),
                pawn,
                weapon,
                token: ActivationToken {
                    start_tick: 10,
                    lane: ActivationLane::Secondary,
                },
                facts: Vec::new(),
                attempts: Vec::new(),
            }
        }

        fn start_input(&self) -> ActivationInput {
            ActivationInput {
                initiation: Some(self.token),
                ..Default::default()
            }
        }

        fn advance_only(
            &mut self,
            tick: u32,
            input: ActivationInput,
        ) -> sim::RemoteActivationProgress {
            let pawn = self.allocator.network_id_for_entity(self.pawn).unwrap().0;
            let mut component = self
                .registry
                .get_component::<WeaponComponent>(self.weapon)
                .unwrap()
                .clone();
            let advance = advance_weapon_activation(
                &mut component,
                ActivationCommand {
                    quick: Default::default(),
                    tick,
                    pawn,
                    real_command: true,
                    input,
                    controller_starts: false,
                    primary: crate::weapon::FireButtonState {
                        pressed: false,
                        active: false,
                    },
                    secondary: crate::weapon::FireButtonState {
                        pressed: false,
                        active: false,
                    },
                },
                16.0,
                false,
                true,
            );
            let recovery_ms = component.cooldown_remaining_ms;
            self.registry.set_component(self.weapon, component).unwrap();
            sim::RemoteActivationProgress {
                pawn: self.pawn,
                owner_client_id: 7,
                weapon: self.weapon,
                tick,
                recovery_ms,
                advance,
                reload_press_cut: false,
            }
        }

        fn record(&mut self, progress: &sim::RemoteActivationProgress) {
            if let Some(shot) = progress.advance.attempted {
                self.attempts.push(shot);
            }
            record_activation_progress(&mut self.allocator, &mut self.queues, progress, |fact| {
                self.facts.push(fact)
            });
        }

        fn tick(&mut self, tick: u32, input: ActivationInput) -> WeaponActivationAdvance {
            let progress = self.advance_only(tick, input);
            self.record(&progress);
            progress.advance
        }

        fn shot(&self, ordinal: u8) -> ShotId {
            ShotId::from_parts(
                self.allocator.network_id_for_entity(self.pawn).unwrap().0,
                self.token.start_tick,
                self.token.lane,
                ordinal,
            )
        }

        fn wire_weapon(&self) -> wire::NetworkId {
            self.allocator.network_id_for_entity(self.weapon).unwrap()
        }
    }

    #[test]
    fn host_outcomes_charge_start_precedes_execution_with_bound_identity_and_resolved_charge() {
        let mut charged = action(1);
        charged["recoveryMs"] = json!(400);
        charged["charge"] = json!({ "minMs": 200, "fullMs": 1000 });
        charged["steps"][0]["scale"] = json!({ "damage": { "op": "input", "name": "charge" } });
        let mut fixture = ExecutionFixture::new(charged, ammo(4));
        fixture.tick(100, fixture.start_input());
        assert_eq!(
            fixture.facts,
            vec![HostActivationFact::Outcome(
                wire::ActivationOutcome::InitiationAccepted {
                    token: wire_token(fixture.token),
                    weapon: fixture.wire_weapon(),
                    host_tick: 102,
                }
            )]
        );
        assert_eq!(
            fixture
                .queues
                .activations
                .live_binding(7, ActivatedWeapon::InHand),
            Some((fixture.shot(0).activation(), fixture.weapon))
        );
        for tick in 101..130 {
            fixture.tick(tick, ActivationInput::default());
        }
        let released = fixture.tick(
            130,
            ActivationInput {
                release: Some(ActivationRelease {
                    token: fixture.token,
                    release_tick: 40,
                }),
                ..Default::default()
            },
        );
        assert!((released.shot.as_ref().unwrap().values.damage - 5.0).abs() < 1.0e-6);
        assert_eq!(
            fixture.facts[1],
            HostActivationFact::Outcome(wire::ActivationOutcome::ExecutionAccepted {
                token: wire_token(fixture.token),
                weapon: fixture.wire_weapon(),
                charge_millionths: 500_000,
                recovery_ticks: 24,
            })
        );
        assert_eq!(
            fixture.facts[2],
            HostActivationFact::Outcome(wire::ActivationOutcome::Completed {
                token: wire_token(fixture.token),
                weapon: fixture.wire_weapon(),
                recovery_ticks: 24,
            })
        );
        assert_eq!(fixture.facts.len(), 3);
        assert_eq!(fixture.attempts, vec![fixture.shot(0)]);
        assert_eq!(
            fixture.queues.activations.status(7, fixture.shot(0), 130),
            OrdinalStatus::Authorized
        );
        assert!(
            fixture
                .queues
                .activations
                .live_binding(7, ActivatedWeapon::InHand)
                .is_none()
        );
        assert_eq!(
            fixture
                .registry
                .get_component::<WeaponComponent>(fixture.weapon)
                .unwrap()
                .magazine,
            3
        );
    }

    #[test]
    fn host_outcomes_burst_settles_each_ordinal_once_and_retains_resource_refusal() {
        for magazine in [3, 2] {
            let mut fixture = ExecutionFixture::new(action(3), ammo(magazine));
            fixture.tick(100, fixture.start_input());
            assert!(matches!(
                fixture.facts[0],
                HostActivationFact::Outcome(wire::ActivationOutcome::InitiationAccepted { .. })
            ));
            assert!(matches!(
                fixture.facts[1],
                HostActivationFact::Outcome(wire::ActivationOutcome::ExecutionAccepted { .. })
            ));
            fixture.tick(101, ActivationInput::default());
            let facts_before_duplicate = fixture.facts.len();
            assert!(
                fixture
                    .tick(101, ActivationInput::default())
                    .attempted
                    .is_none()
            );
            assert_eq!(fixture.facts.len(), facts_before_duplicate);
            fixture.tick(102, ActivationInput::default());
            assert_eq!(
                fixture.attempts,
                vec![fixture.shot(0), fixture.shot(1), fixture.shot(2)]
            );
            assert!(
                fixture
                    .queues
                    .activations
                    .live_binding(7, ActivatedWeapon::InHand)
                    .is_none()
            );
            for ordinal in 0..3 {
                let status = fixture
                    .queues
                    .activations
                    .status(7, fixture.shot(ordinal), 102);
                assert_eq!(
                    status,
                    if ordinal == 2 && magazine == 2 {
                        OrdinalStatus::Rejected
                    } else {
                        OrdinalStatus::Authorized
                    }
                );
            }
            let refusal_facts = fixture
                .facts
                .iter()
                .filter(|fact| matches!(fact, HostActivationFact::ShotVerdict { .. }))
                .copied()
                .collect::<Vec<_>>();
            if magazine == 2 {
                assert_eq!(
                    refusal_facts,
                    vec![HostActivationFact::ShotVerdict {
                        shot_id: fixture.shot(2),
                        accept: false,
                        hit_accepted: false
                    }]
                );
                assert_eq!(
                    fixture.facts.last(),
                    Some(&HostActivationFact::Outcome(
                        wire::ActivationOutcome::Cancelled {
                            token: wire_token(fixture.token),
                            weapon: fixture.wire_weapon(),
                            recovery_ticks: 18,
                        }
                    ))
                );
                // A later declaration cannot promote an already refused attempt.
                fixture
                    .queues
                    .activations
                    .settle_shot(7, fixture.shot(2), true);
                assert_eq!(
                    fixture.queues.activations.status(7, fixture.shot(2), 102),
                    OrdinalStatus::Rejected
                );
            } else {
                assert!(refusal_facts.is_empty());
                assert_eq!(
                    fixture.facts.last(),
                    Some(&HostActivationFact::Outcome(
                        wire::ActivationOutcome::Completed {
                            token: wire_token(fixture.token),
                            weapon: fixture.wire_weapon(),
                            recovery_ticks: 18,
                        }
                    ))
                );
            }
            let component = fixture
                .registry
                .get_component::<WeaponComponent>(fixture.weapon)
                .unwrap();
            assert_eq!(component.magazine, 0);
            assert_eq!(component.state, WieldableState::Idle);
            assert!((component.cooldown_remaining_ms - 300.0).abs() < 1.0e-6);
        }
    }

    #[test]
    fn host_outcomes_scale_refusal_preserves_the_denied_attempt_without_spending() {
        let mut scaled = action(1);
        scaled["steps"][0]["scale"] = json!({ "damage": 2 });
        let mut fixture = ExecutionFixture::new(scaled, ammo(4));
        let mut component = fixture
            .registry
            .get_component::<WeaponComponent>(fixture.weapon)
            .unwrap()
            .clone();
        component.damage = f32::MAX;
        fixture
            .registry
            .set_component(fixture.weapon, component)
            .unwrap();
        let refused = fixture.tick(100, fixture.start_input());
        assert_eq!(
            refused.authorization,
            Some(crate::weapon::WeaponFireAuthorization::Rejected)
        );
        assert_eq!(
            fixture.facts[2],
            HostActivationFact::ShotVerdict {
                shot_id: fixture.shot(0),
                accept: false,
                hit_accepted: false
            }
        );
        assert!(matches!(
            fixture.facts.last(),
            Some(HostActivationFact::Outcome(
                wire::ActivationOutcome::Cancelled { .. }
            ))
        ));
        assert_eq!(fixture.facts.len(), 4);
        assert_eq!(
            fixture.queues.activations.status(7, fixture.shot(0), 100),
            OrdinalStatus::Rejected
        );
        assert!(
            fixture
                .queues
                .activations
                .live_binding(7, ActivatedWeapon::InHand)
                .is_none()
        );
        let component = fixture
            .registry
            .get_component::<WeaponComponent>(fixture.weapon)
            .unwrap();
        assert_eq!(component.magazine, 4);
        assert!(component.cooldown_remaining_ms.abs() < 1.0e-6);
    }

    #[test]
    fn host_outcomes_explicit_cancel_retains_prior_shot_and_rejects_unissued_ordinals() {
        let mut fixture = ExecutionFixture::new(action(3), ammo(4));
        fixture.tick(100, fixture.start_input());
        fixture.tick(
            101,
            ActivationInput {
                cancel: Some(fixture.token),
                ..Default::default()
            },
        );
        assert_eq!(
            fixture.facts.last(),
            Some(&HostActivationFact::Outcome(
                wire::ActivationOutcome::Cancelled {
                    token: wire_token(fixture.token),
                    weapon: fixture.wire_weapon(),
                    recovery_ticks: 18,
                }
            ))
        );
        assert_eq!(
            fixture.queues.activations.status(7, fixture.shot(0), 101),
            OrdinalStatus::Authorized
        );
        for ordinal in 1..3 {
            assert_eq!(
                fixture
                    .queues
                    .activations
                    .status(7, fixture.shot(ordinal), 101),
                OrdinalStatus::Rejected
            );
        }
        assert!(
            fixture
                .tick(102, ActivationInput::default())
                .attempted
                .is_none()
        );
        assert_eq!(fixture.attempts, vec![fixture.shot(0)]);
        assert!(
            fixture
                .queues
                .activations
                .live_binding(7, ActivatedWeapon::InHand)
                .is_none()
        );
        assert_eq!(
            fixture
                .registry
                .get_component::<WeaponComponent>(fixture.weapon)
                .unwrap()
                .magazine,
            3
        );
    }

    #[test]
    fn host_outcomes_install_the_admitted_program_snapshot_after_descriptor_replacement() {
        let mut charged = action(1);
        charged["charge"] = json!({ "minMs": 200, "fullMs": 1000 });
        let mut fixture = ExecutionFixture::new(charged, ammo(4));
        let progress = fixture.advance_only(100, fixture.start_input());
        let mut component = fixture
            .registry
            .get_component::<WeaponComponent>(fixture.weapon)
            .unwrap()
            .clone();
        let replacement: WeaponDescriptor = serde_json::from_value(json!({
            "damage": 25, "range": 100, "resolution": "hitscan", "primary": action(3),
        }))
        .unwrap();
        component.refresh_from_descriptor(&replacement);
        fixture
            .registry
            .set_component(fixture.weapon, component)
            .unwrap();
        fixture.record(&progress);
        assert_eq!(
            fixture.queues.activations.status(7, fixture.shot(0), 100),
            OrdinalStatus::Pending { deadline: 3880 }
        );
        assert_eq!(
            fixture.queues.activations.status(7, fixture.shot(1), 100),
            OrdinalStatus::Rejected
        );
        assert_eq!(
            fixture.facts,
            vec![HostActivationFact::Outcome(
                wire::ActivationOutcome::InitiationAccepted {
                    token: wire_token(fixture.token),
                    weapon: fixture.wire_weapon(),
                    host_tick: 102,
                }
            )]
        );
    }

    fn fixture() -> (
        EntityRegistry,
        EntityId,
        EntityId,
        ActivationId,
        WeaponDescriptor,
    ) {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        let weapon = registry.spawn(Transform::default());
        let descriptor: WeaponDescriptor = serde_json::from_value(serde_json::json!({
            "damage": 10, "range": 100, "resolution": "hitscan",
            "primary": { "trigger": "press", "recoveryMs": 300, "steps": [{ "kind": "shot" }] },
            "ammo": { "resource": { "kind": "resource", "name": "rounds" }, "magazine": 10, "reserve": 0 },
        }))
        .unwrap();
        let id = ActivationId {
            pawn: 4,
            token: ActivationToken {
                start_tick: 12,
                lane: ActivationLane::Primary,
            },
        };
        let mut component =
            WeaponComponent::from_descriptor_with_canonical(&descriptor, Some("ion"));
        component.state = WieldableState::Executing(ActivationCursor {
            token: id.token,
            pawn: id.pawn,
            accepted_tick: 12,
            last_real_tick: 13,
            last_advanced_tick: Some(13),
            phase: ActivationPhase::Executing,
            step: 0,
            ordinal: 0,
            due_tick: 20,
            charge: 1.0,
            mode: None,
            strike: None,
        });
        component.magazine = 4;
        component.cooldown_remaining_ms = 87.0;
        registry.set_component(weapon, component).unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(weapon);
        registry.set_component(pawn, inventory).unwrap();
        (registry, pawn, weapon, id, descriptor)
    }

    fn wire_command(
        client_tick: u32,
        firing_slot: u8,
        start: Option<ActivationToken>,
    ) -> wire::InputCommand {
        wire::InputCommand {
            quick_button: postretro_net::wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            teleport_yaw_stamp: 0.0,
            client_tick,
            movement: wire::WireMovementInput {
                assist_held: false,
                wish_dir: [0.0; 2],
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                facing_yaw: 0.25,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
                aim_pitch: 0.1,
                firing_slot,
            },
            fire_button: wire::WireFireButtonState {
                pressed: start.is_some(),
                active: start.is_some(),
            },
            secondary_button: wire::WireFireButtonState {
                pressed: false,
                active: false,
            },
            reload: false,
            activation: wire::WireActivationInput {
                initiation: start.map(wire_token),
                release: None,
                cancel: None,
                attack_mode_press: 0,
                ..Default::default()
            },
        }
    }

    /// Ingest `commands` for client 7 as one backlog and resolve once.
    fn resolve_backlog(
        queues: &mut netcode::HostCommandQueues,
        pawn: EntityId,
        commands: impl IntoIterator<Item = wire::InputCommand>,
    ) -> netcode::ResolvedPawnCommand {
        for command in commands {
            assert!(queues.ingest_for_test(7, &command));
        }
        let mut owners = netcode::MovementOwners::default();
        owners.set_for_test(pawn, 7);
        netcode::host_resolve_remote_commands(&owners, queues)
            .pop()
            .expect("the backlog resolves")
    }

    // Regression: a retained start the lane refused reported the recovery of the
    // weapon the delivering command named, which the client then adopted onto
    // the start's own weapon.
    #[test]
    fn lane_refusal_names_the_refused_starts_own_weapon() {
        let (mut registry, pawn, weapon, _, descriptor) = fixture();
        let other = registry.spawn(Transform::default());
        registry
            .set_component(
                other,
                WeaponComponent::from_descriptor_with_canonical(&descriptor, Some("other")),
            )
            .unwrap();
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.wieldables[1] = Some(other);
        registry.set_component(pawn, inventory).unwrap();
        let start = ActivationToken {
            start_tick: 1,
            lane: ActivationLane::Primary,
        };
        let mut queues = netcode::HostCommandQueues::default();
        // The start rides slot 0; the client then switches, so the backlog that
        // survives the trim names slot 1. A later terminal settles the start
        // while it waits, so the lane refuses it.
        let backlog = (1..=12)
            .map(|tick| wire_command(tick, u8::from(tick > 1), (tick == 1).then_some(start)));
        for command in backlog {
            assert!(queues.ingest_for_test(7, &command));
        }
        queues.activation_terminal(
            7,
            ActivationToken {
                start_tick: 5,
                ..start
            },
        );
        let resolved = resolve_backlog(&mut queues, pawn, Vec::new());
        assert_eq!(resolved.rejected_activation, Some(start));
        assert_eq!(resolved.command.firing_slot, 1);
        assert_eq!(
            refused_start_weapon(&registry, &queues, 7, pawn, start),
            Some(weapon)
        );
    }

    // Regression: a start whose command playout yielded past, delivered by a
    // later copy of that command, was judged by the fire gate of the resolution
    // that delivered it, so a vault begun in between refused it.
    #[test]
    fn a_start_arriving_after_playout_yielded_past_its_tick_keeps_that_ticks_fire_gate() {
        let (_, pawn, ..) = fixture();
        let mut owners = netcode::MovementOwners::default();
        owners.set_for_test(pawn, 7);
        // Resolve once, stamping as the host does with the pawn's fire gate.
        let resolve = |queues: &mut netcode::HostCommandQueues, blocked: bool| {
            let resolved = netcode::host_resolve_remote_commands(&owners, queues)
                .pop()
                .expect("the client resolves");
            queues.stamp_start_fire_gate(7, resolved.client_tick, blocked, Default::default());
            resolved
        };
        let start = ActivationToken {
            start_tick: 3,
            lane: ActivationLane::Primary,
        };
        let mut queues = netcode::HostCommandQueues::default();
        for tick in [1, 2] {
            assert!(queues.ingest_for_test(7, &wire_command(tick, 0, None)));
        }
        resolve(&mut queues, false);
        resolve(&mut queues, false);
        // Tick 3 is lost; tick 4's arrival makes playout yield past it.
        assert!(queues.ingest_for_test(7, &wire_command(4, 0, None)));
        assert_eq!(resolve(&mut queues, false).client_tick, 3);
        assert!(queues.ingest_for_test(7, &wire_command(5, 0, None)));
        assert_eq!(
            resolve(&mut queues, true).client_tick,
            4,
            "the pawn starts tick 4 vaulting"
        );
        // A later copy of tick 3 is stale, but its start is retained.
        assert!(!queues.ingest_for_test(7, &wire_command(3, 0, Some(start))));
        assert!(queues.ingest_for_test(7, &wire_command(6, 0, None)));
        let delivered = resolve(&mut queues, true);
        assert_eq!(delivered.command.activation.initiation, Some(start));
        assert_eq!(
            queues.start_fire_blocked(7, start),
            Some(false),
            "judged by its own tick, which started before the vault"
        );
    }

    // Regression: a charged action's release, delivered on its start's tick,
    // fired along the start's captured aim; it fires along the delivering aim.
    #[test]
    fn start_aim_applies_only_to_an_uncharged_action() {
        let (mut registry, pawn, weapon, _, _) = fixture();
        let start = ActivationToken {
            start_tick: 1,
            lane: ActivationLane::Primary,
        };
        let mut queues = netcode::HostCommandQueues::default();
        let resolved = resolve_backlog(
            &mut queues,
            pawn,
            [wire_command(1, 0, Some(start)), wire_command(2, 0, None)],
        );
        assert_eq!(resolved.command.activation.initiation, Some(start));
        let command = sim::RemotePawnCommand {
            quick: None,
            reload_press_tick: None,
            equip: Default::default(),
            real_command: true,
            rejected_activation: None,
            pawn,
            owner_client_id: 7,
            weapon: Some(weapon),
            shot_id: None,
            fire_tick: 0,
            client_tick: resolved.client_tick,
            aim_pitch: 0.0,
            start_aim: None,
            command: resolved.command.clone(),
        };
        let shooter = Shooter::of(&command);
        let aim = start_aim(&registry, &queues, shooter, weapon, start, None)
            .expect("an uncharged start keeps its aim");
        assert!((aim.pitch - 0.1).abs() < 1.0e-6 && (aim.yaw - 0.25).abs() < 1.0e-6);
        let mut charged = action(1);
        charged["charge"] = json!({ "minMs": 200, "fullMs": 1000 });
        let descriptor: WeaponDescriptor = serde_json::from_value(json!({
            "damage": 10, "range": 100, "resolution": "hitscan", "primary": charged,
        }))
        .unwrap();
        registry
            .set_component(
                weapon,
                WeaponComponent::from_descriptor_with_canonical(
                    &descriptor.validate().unwrap(),
                    Some("charged"),
                ),
            )
            .unwrap();
        assert_eq!(
            start_aim(&registry, &queues, shooter, weapon, start, None),
            None
        );
    }

    #[test]
    fn lifecycle_binding_retains_the_owned_instance_through_slot_lag_and_detects_replacement() {
        let (mut registry, pawn, weapon, id, mut descriptor) = fixture();
        assert!(binding_is_live(&registry, pawn, id, weapon));
        let other = registry.spawn(Transform::default());
        let mut inventory = registry.get_component::<Inventory>(pawn).unwrap().clone();
        inventory.wieldables[1] = Some(other);
        inventory.active_slot = 1;
        registry.set_component(pawn, inventory).unwrap();
        assert!(
            binding_is_live(&registry, pawn, id, weapon),
            "firing-slot ownership can lead the host's active slot"
        );
        let mut component = registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        descriptor.damage = 25.0;
        component.refresh_from_descriptor(&descriptor);
        registry.set_component(weapon, component).unwrap();
        assert!(!binding_is_live(&registry, pawn, id, weapon));
        let component = registry.get_component::<WeaponComponent>(weapon).unwrap();
        assert_eq!(component.magazine, 4);
        assert!((component.cooldown_remaining_ms - 87.0).abs() < 1.0e-6);
    }

    #[test]
    fn lifecycle_binding_rejects_depleted_disowned_missing_and_different_executions() {
        let (mut registry, pawn, weapon, id, _) = fixture();
        let health = HealthComponent::from_descriptor(&postretro_foundation::HealthDescriptor {
            max: 100.0,
            hitbox: None,
            zone_multipliers: Default::default(),
            ..Default::default()
        });
        registry.set_component(pawn, health.clone()).unwrap();
        assert!(binding_is_live(&registry, pawn, id, weapon));
        let mut dead = health.clone();
        dead.current = 0.0;
        registry.set_component(pawn, dead).unwrap();
        assert!(!binding_is_live(&registry, pawn, id, weapon));
        registry.set_component(pawn, health).unwrap();
        let mut later = id;
        later.token.start_tick += 1;
        assert!(!binding_is_live(&registry, pawn, later, weapon));
        registry.set_component(pawn, Inventory::default()).unwrap();
        assert!(!binding_is_live(&registry, pawn, id, weapon));
        registry.despawn(weapon).unwrap();
        assert!(!binding_is_live(&registry, pawn, id, weapon));
    }
}
