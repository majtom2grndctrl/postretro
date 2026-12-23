// A switch speed across joins, levels, respawns, demotion and pickups.
// See: context/lib/networking.md §Slot lifecycle · context/lib/entity_model.md §5
use super::fixture::SlotTimings;
use super::latched::{assert_host_raise_ends, press_until_ready};
use super::speed_fixture::{SpeedJoin, equip, hands_seed};
use super::*;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_entities::{RespawnPlacement, RespawnPlacements};
use postretro_foundation::{NumberOrIr, WeaponSpeedDescriptor};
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
            self.reset_host_level_through_endpoint();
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
            seats: BTreeMap::from([(super::speed_fixture::SEAT, 0)]),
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

#[test]
fn picked_up_weapon_uses_the_new_wielders_speed() {
    let mut fixture = Fixture::with_switch_stat(TIMINGS, mandated_link());
    let next = fixture.settle_switch_stat(1.0, 90);
    let weapon = fixture.host_actors.weapon;
    let mut drop = neutral();
    drop.drop_pressed = true;
    drop.movement.drop_pressed = true;
    fixture.step(next, drop);
    fixture.idle(next + 1, 40);

    // The listen host's own player takes it, at another speed, and drops it.
    let host_player = fixture.host.borrow().local_player_movement_pawn().unwrap();
    {
        let mut registry = fixture.host.borrow_mut();
        let speed = WeaponSpeedDescriptor {
            switch: Some(NumberOrIr::Literal(5.0)),
            reload: None,
        };
        registry
            .set_component(
                host_player,
                WeaponSpeedComponent::from_descriptor(&speed, None),
            )
            .unwrap();
        registry
            .set_component(host_player, Inventory::default())
            .unwrap();
        assert!(sim::acquire_wieldable_at_for_test(
            &mut registry,
            host_player,
            0,
            weapon
        ));
    }
    fixture.idle(next + 41, 5);
    fixture.host_player_drops = true;
    fixture.idle(next + 46, 5);
    assert!(
        fixture
            .host
            .borrow()
            .get_component::<Inventory>(host_player)
            .unwrap()
            .wieldables[0]
            .is_none()
    );

    // The remote player picks it up again and switches to it, then away.
    assert!(sim::acquire_wieldable_at_for_test(
        &mut fixture.host.borrow_mut(),
        fixture.host_actors.pawn,
        0,
        weapon
    ));
    fixture.idle(next + 51, 40);
    let earlier = fixture.host_selection_changes().len();
    let press = next + 91;
    let to = press_until_ready(&mut fixture, 0, press);
    assert_eq!((to.repoint, to.raised), (press + 17, press + 23));
    fixture.idle(to.raised + 1, 40);
    assert_host_raise_ends(&fixture, 0, to.raised);
    let press = to.raised + 41;
    let away = press_until_ready(&mut fixture, 2, press);
    assert_eq!((away.repoint, away.raised), (press + 17, press + 23));
    fixture.idle(away.raised + 1, 40);
    assert_host_raise_ends(&fixture, 2, away.raised);
    assert_eq!(
        fixture.host_selection_changes()[earlier..],
        [(to.repoint, 0), (away.repoint, 2)]
    );
}
