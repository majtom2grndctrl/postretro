// A switch speed across joins, levels, respawns, demotion and pickups.
// See: context/lib/networking.md §Slot lifecycle · context/lib/entity_model.md §5
use super::fixture::SlotTimings;
use super::latched::{assert_host_raise_ends, press_until_ready};
use super::speed_fixture::{LOADER, SEAT, SpeedJoin, equip, hands_seed, set_seat_skill};
use super::*;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::{AmmoReserve, EntityTypeDescriptor, RespawnPlacement, RespawnPlacements};
use postretro_foundation::{NumberOrIr, WeaponResource, WeaponSpeedDescriptor};
use postretro_scripting_core::reaction_registry::ReactionPrimitiveRegistry;

/// 600 ms down and 200 ms up: 18 and 6 ticks at the stat's speed 2.
const TIMINGS: SlotTimings = [equip(600, 200); 4];

fn payload_speed(bytes: &[u8]) -> f64 {
    let payload: Value = serde_json::from_slice(bytes).unwrap();
    payload["weapon_switch_speed"].as_f64().unwrap()
}

impl Fixture {
    fn received_speeds(&self) -> Vec<f64> {
        let receive = self.receive.as_ref().unwrap();
        receive
            .received_tuning
            .iter()
            .map(|bytes| payload_speed(bytes))
            .collect()
    }

    /// Leave the level, on both peers or by demoting the client alone, and
    /// idle until its pawn is gone.
    fn leave_level(&mut self, next: u32, unload: bool) -> u32 {
        self.lifecycle_drive = true;
        self.weapon_only_input = true;
        self.retired_pawn_network = Some(self.pawn_network());
        self.server.set_level_parity(None);
        if unload {
            self.reset_host_level_through_endpoint(&mut Default::default());
        }
        self.idle(next, 70);
        assert!(
            self.queues
                .queue_state_for_test(self.shooter_client_id)
                .is_none()
        );
        next + 70
    }

    /// Reveal a level again, through production's participation entry.
    fn enter_level(&mut self, unloaded: bool) {
        self.server
            .set_level_parity(Some(("test-level".into(), [0x5a; 32])));
        postretro_net::harness::reveal_both(&mut self.server, &mut self.client, "test-level");
        let observer = &mut self.switch_receive.as_mut().unwrap().observer;
        postretro_net::harness::reveal_both(&mut self.server, &mut observer.client, "test-level");
        if unloaded {
            observer.registry = EntityRegistry::new();
            observer.replication = Default::default();
            observer.state = Default::default();
            observer.prediction = Default::default();
        }
    }

    fn client_holds_weapons(&self) -> bool {
        self.local
            .borrow()
            .get_component::<Inventory>(self.local_actors.pawn)
            .is_ok()
    }

    /// Down the owner and respawn it through the authored reaction.
    fn respawn_owner(&mut self) {
        let ctx = self.host_ctx.clone().unwrap();
        let pawn = self.host_actors.pawn;
        let mut registry = self.host.borrow_mut();
        let center = registry.get_component::<Transform>(pawn).unwrap().position;
        let capsule = &registry
            .get_component::<PlayerMovementComponent>(pawn)
            .unwrap()
            .capsule;
        let feet = center - Vec3::Y * (capsule.radius + capsule.half_height);
        *ctx.respawn_placements.borrow_mut() = RespawnPlacements {
            seats: BTreeMap::from([(SEAT, 0)]),
            map_order: vec![RespawnPlacement {
                map_index: 0,
                foot_anchor: feet + Vec3::X * 10.0,
                yaw: 0.0,
            }],
            first_player: Some(0),
        };
        postretro_sim::life_state_commands::set_life_state(&ctx, &mut registry, &[pawn], "down");
        let mut reactions = ReactionPrimitiveRegistry::new();
        postretro_sim::respawn_commands::register_respawn_reaction_primitives(
            &mut reactions,
            ctx.clone(),
        );
        assert!(
            reactions
                .dispatch(
                    "respawn",
                    &mut registry,
                    &[pawn],
                    &json!({"state": "alive"})
                )
                .unwrap()
        );
    }

    /// The first switch from `press` runs at speed 2 on both peers.
    fn assert_first_switch_at_speed_two(&mut self, press: u32, case: &str) {
        assert_eq!(self.host_switch_speed(), 2.0, "{case}");
        assert_eq!(self.client_switch_speed(), 2.0, "{case}");
        let declared = self.sent_switches.len();
        // A level change leaves host ticks no command resolved on.
        self.resolved_commands.clear();
        self.host_active.clear();
        let switch = press_until_ready(self, 1, press);
        assert_eq!(
            (switch.repoint, switch.raised),
            (press + 17, press + 23),
            "{case}"
        );
        self.idle(switch.raised + 1, 60);
        assert_eq!(self.sent_switches.len(), declared + 1, "{case}");
        assert_eq!(
            self.host_selection_changes(),
            [(switch.repoint, 1)],
            "{case}"
        );
        assert_host_raise_ends(self, 1, switch.raised);
    }
}

#[test]
fn first_switch_runs_at_the_stats_speed_after_a_seeded_join() {
    for payload_after_baseline in [false, true] {
        let join = SpeedJoin {
            seed: Some(hands_seed(1.0)),
            payload_after_baseline,
            ..Default::default()
        };
        let mut fixture = Fixture::with_switch_stat_join(TIMINGS, mandated_link(), join);
        let speeds = fixture.received_speeds();
        assert!(
            speeds.iter().all(|speed| *speed == 2.0),
            "the entry payload already carries the seeded speed: {speeds:?}"
        );
        fixture.assert_first_switch_at_speed_two(90, "seeded join");
    }
}

#[test]
fn first_switch_runs_at_the_stats_speed_after_a_late_seed() {
    for payload_after_baseline in [false, true] {
        let join = SpeedJoin {
            seed: None,
            payload_after_baseline,
            ..Default::default()
        };
        let mut fixture = Fixture::with_switch_stat_join(TIMINGS, mandated_link(), join);
        assert_eq!(fixture.host_switch_speed(), 1.0);
        fixture.apply_join_seed(hands_seed(1.0));
        assert_eq!(fixture.host_switch_speed(), 2.0, "no tick needed");
        fixture.idle(90, 20);
        fixture.assert_first_switch_at_speed_two(110, "late seed");
    }
}

#[test]
fn first_switch_runs_at_the_stats_speed_after_a_level_change() {
    for payload_after_baseline in [false, true] {
        let mut fixture = Fixture::with_switch_stat(TIMINGS, mandated_link());
        let next = fixture.settle_switch_stat(1.0, 90);
        let next = fixture.leave_level(next, true);
        let earlier = fixture.received_speeds().len();
        if payload_after_baseline {
            fixture.hold_tuning_updates();
        }
        fixture.enter_level(true);
        fixture.idle(next, 60);
        assert!(fixture.client.is_participating());
        if payload_after_baseline {
            assert!(!fixture.client_holds_weapons(), "armed before its payload");
            assert_eq!(fixture.client_switch_speed(), 1.0);
            fixture.release_tuning();
        }
        fixture.idle(next + 60, 30);
        let arrived = fixture.received_speeds()[earlier..].to_vec();
        assert!(!arrived.is_empty());
        assert!(arrived.iter().all(|speed| *speed == 2.0), "{arrived:?}");
        fixture.assert_first_switch_at_speed_two(next + 90, "level change");
    }
}

// A respawn keeps the pawn, so its record and the payload race instead of a
// baseline and the payload.
#[test]
fn first_switch_runs_at_the_stats_speed_after_a_respawn() {
    for payload_after_respawn in [false, true] {
        let mut fixture = Fixture::with_switch_stat(TIMINGS, mandated_link());
        if payload_after_respawn {
            fixture.hold_tuning_updates();
        }
        fixture.set_switch_stat(1.0);
        let pawn = fixture.host_actors.pawn;
        fixture.respawn_owner();
        fixture.idle(90, 40);
        assert_eq!(fixture.host_actors.pawn, pawn);
        for (registry, pawn) in [
            (&fixture.host, pawn),
            (&fixture.local, fixture.local_actors.pawn),
        ] {
            let registry = registry.borrow();
            let at = registry.get_component::<Transform>(pawn).unwrap().position;
            assert!((at.x - 10.0).abs() < 0.5, "respawned at {at}");
        }
        if payload_after_respawn {
            assert_eq!(fixture.client_switch_speed(), 1.0);
            fixture.release_tuning();
        }
        fixture.assert_first_switch_at_speed_two(130, "respawn");
    }
}

#[test]
fn speed_drops_at_demotion_and_unload() {
    for unload in [false, true] {
        let mut fixture = Fixture::with_switch_stat(TIMINGS, mandated_link());
        let next = fixture.settle_switch_stat(1.0, 90);
        assert_eq!(fixture.client_switch_speed(), 2.0);
        let mut next = fixture.leave_level(next, unload);
        assert_eq!(fixture.client_switch_speed(), 1.0, "unload {unload}");
        let endpoint = &fixture.receive.as_ref().unwrap().endpoint;
        assert!(endpoint.client_host_environment().is_none());

        // The stat moves on while the client is away, so the earlier speed
        // would show if anything had kept it.
        fixture.set_switch_stat(2.0);
        fixture.enter_level(unload);
        let mut held = Vec::new();
        for _ in 0..90 {
            fixture.step(next, neutral());
            next += 1;
            held.push(fixture.client_switch_speed());
        }
        held.dedup();
        assert_eq!(held, [1.0, 3.0], "unload {unload}");
        // At speed 3, 200 ms down takes 12 ticks and 67 ms up takes 5.
        let switch = press_until_ready(&mut fixture, 1, next);
        assert_eq!((switch.repoint, switch.raised), (next + 11, next + 16));
    }
}

/// Every weapon's authored reload.
const RELOAD_MS: u32 = 900;

fn slow_reloads(descriptors: &mut [EntityTypeDescriptor]) {
    for weapon in descriptors.iter_mut().filter_map(|d| d.weapon.as_mut()) {
        let Some(WeaponResource::Ammo(ammo)) = weapon.resource.as_mut() else {
            panic!("the fixture's weapons hold ammo")
        };
        ammo.reload_ms = RELOAD_MS;
    }
}

impl Fixture {
    /// Give the listen host's own player `command` for one tick, then step
    /// until `done`. Returns the ticks it took, the command's own included.
    fn host_player_acts(
        &mut self,
        next: &mut u32,
        command: sim::SimCommand,
        done: impl Fn(&EntityRegistry) -> bool,
    ) -> u32 {
        self.host_player_command = Some(command);
        for ticks in 1..200 {
            self.step(*next, neutral());
            *next += 1;
            if done(&self.host.borrow()) {
                return ticks;
            }
        }
        panic!("the host player never finished");
    }

    /// Host ticks from each reload of `weapon` starting to its completion.
    fn reload_ticks(&self, weapon: EntityId) -> Vec<(u32, u32)> {
        let mut reloads = Vec::new();
        for &(tick, reloaded, outcome) in &self.reloads {
            match outcome {
                sim::ReloadOutcome::Started if reloaded == weapon => reloads.push((tick, 0)),
                sim::ReloadOutcome::Completed { .. } if reloaded == weapon => {
                    let (started, took) = reloads.last_mut().unwrap();
                    *took = tick - *started;
                }
                _ => {}
            }
        }
        reloads
    }
}

fn reloading() -> sim::SimCommand {
    let mut command = neutral();
    command.reload = true;
    command
}

fn empty_magazine(fixture: &Fixture, weapon: EntityId) {
    let mut registry = fixture.host.borrow_mut();
    let Ok(ComponentValue::Weapon(weapon)) =
        registry.get_component_value_mut(weapon, ComponentKind::Weapon)
    else {
        panic!("a weapon entity")
    };
    weapon.magazine = 0;
}

#[test]
fn picked_up_weapon_uses_the_new_wielders_speed() {
    let join = SpeedJoin {
        edit: Some(slow_reloads),
        ..Default::default()
    };
    let mut fixture = Fixture::with_switch_stat_join(TIMINGS, mandated_link(), join);
    // The remote player switches at speed 2 and reloads at 1.5.
    set_seat_skill(fixture.host_ctx.as_ref().unwrap(), SEAT, LOADER, 0.5);
    let mut next = fixture.settle_switch_stat(1.0, 90);
    let weapon = fixture.host_actors.weapon;
    let mut drop = neutral();
    drop.drop_pressed = true;
    drop.movement.drop_pressed = true;
    fixture.step(next, drop);
    fixture.idle(next + 1, 40);
    next += 41;

    // The listen host's own player, who does both at speed 5, takes it beside
    // a weapon of its own.
    let host_player = fixture.host.borrow().local_player_movement_pawn().unwrap();
    {
        let mut registry = fixture.host.borrow_mut();
        // On the floor, which this player's own movement never settles it onto:
        // a body sunk in it could carry nothing away to drop.
        registry
            .set_component(
                host_player,
                Transform {
                    position: Vec3::new(20.0, 1.2, 0.0),
                    ..Transform::default()
                },
            )
            .unwrap();
        let speed = WeaponSpeedDescriptor {
            switch: Some(NumberOrIr::Literal(5.0)),
            reload: Some(NumberOrIr::Literal(5.0)),
            attack: None,
        };
        registry
            .set_component(
                host_player,
                WeaponSpeedComponent::from_descriptor(&speed, None),
            )
            .unwrap();
        let picked_up = registry
            .get_component::<WeaponComponent>(weapon)
            .unwrap()
            .clone();
        registry
            .set_component(host_player, AmmoReserve::default())
            .unwrap();
        assert_eq!(
            postretro_entities::components::grant::grant_ammo(
                &mut registry,
                host_player,
                &picked_up.ammo.as_ref().unwrap().ammo_type,
                500.0,
            ),
            postretro_entities::components::grant::GrantOutcome::Applied
        );
        let own = registry.spawn(Transform::default());
        registry.set_component(own, picked_up).unwrap();
        registry
            .set_component(host_player, Inventory::default())
            .unwrap();
        // Its own first, so that is the one in hand.
        for (slot, weapon) in [(1, own), (0, weapon)] {
            assert!(sim::acquire_wieldable_at_for_test(
                &mut registry,
                host_player,
                slot,
                weapon
            ));
        }
    }
    fixture.idle(next, 5);
    next += 5;
    let state = |registry: &EntityRegistry| {
        let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
        weapon.state
    };

    // It switches to the weapon and reloads it: 120 ms down, 40 ms up and
    // 180 ms, in 8, 3 and 11 ticks.
    let lowered = fixture.host_player_acts(&mut next, selecting(0), |registry| {
        state(registry) == WieldableState::Raising
    });
    let raised = fixture.host_player_acts(&mut next, neutral(), |registry| {
        state(registry) == WieldableState::Idle
    });
    assert_eq!((lowered, raised), (8, 3));
    empty_magazine(&fixture, weapon);
    fixture.host_player_acts(&mut next, reloading(), |registry| {
        state(registry) == WieldableState::Idle
    });
    // The start tick counts.
    let reloads = fixture.reload_ticks(weapon);
    assert!(matches!(reloads[..], [(_, 10)]), "{reloads:?}");
    fixture.host_player_drops = true;
    fixture.idle(next, 5);
    next += 5;
    assert!(
        fixture
            .host
            .borrow()
            .get_component::<Inventory>(host_player)
            .unwrap()
            .wieldables[0]
            .is_none()
    );

    // The remote player picks it up again and switches to it.
    assert!(sim::acquire_wieldable_at_for_test(
        &mut fixture.host.borrow_mut(),
        fixture.host_actors.pawn,
        0,
        weapon
    ));
    empty_magazine(&fixture, weapon);
    fixture.idle(next, 40);
    let earlier = fixture.host_selection_changes().len();
    let press = next + 40;
    let to = press_until_ready(&mut fixture, 0, press);
    assert_eq!((to.repoint, to.raised), (press + 17, press + 23));
    fixture.idle(to.raised + 1, 40);
    assert_host_raise_ends(&fixture, 0, to.raised);

    // It reloads it: 600 ms, 36 ticks, the start tick the first of them.
    let press = to.raised + 41;
    let mut meter = Vec::new();
    let mut command = reloading();
    for tick in press..press + 80 {
        fixture.step(tick, std::mem::replace(&mut command, neutral()));
        let shown = &fixture.projection;
        if shown.reload_active.is_some_and(|sample| sample.value) {
            meter.push((tick, shown.reload_progress.unwrap().value));
        }
    }
    let reloads = fixture.reload_ticks(weapon);
    let [_, (started, took)] = reloads[..] else {
        panic!("the remote player reloads once: {reloads:?}")
    };
    let (_, resolved) = fixture
        .resolved_commands
        .iter()
        .find(|(tick, _)| *tick == started)
        .unwrap();
    assert_eq!(resolved.reload_press_tick, Some(press));
    assert_eq!(took, 35);
    // The client's meter runs to its end over that time, give or take what the
    // link's 60 ms of jitter and the two ticks between snapshots move.
    let ((first, _), (last, full)) = (meter[0], *meter.last().unwrap());
    assert!(full > 0.9, "{meter:?}");
    assert!((30..=42).contains(&(last + 1 - first)), "{meter:?}");

    // Then it switches away.
    let press = press + 80;
    let away = press_until_ready(&mut fixture, 2, press);
    assert_eq!((away.repoint, away.raised), (press + 17, press + 23));
    fixture.idle(away.raised + 1, 40);
    assert_host_raise_ends(&fixture, 2, away.raised);
    assert_eq!(
        fixture.host_selection_changes()[earlier..],
        [(to.repoint, 0), (away.repoint, 2)]
    );
}
