// Weapon switches applied in client-tick order with retained starts and presses.
// See: context/lib/networking.md §Host input command queue · context/lib/testing_guide.md

use super::*;
use std::ops::Range;

const START: u32 = 1000;

impl Fixture {
    /// Drive client ticks `START..START + ticks` with `command(offset)`, then
    /// idle. Input commands stamped inside `stall`, and the switch declarations
    /// made on them, are withheld until it ends, as in an outage or host hitch.
    /// The backlog then lands at once, so the host's playout and lanes, not
    /// arrival, decide what applies first.
    fn run_stalled(
        &mut self,
        ticks: u32,
        stall: Range<u32>,
        command: impl Fn(u32) -> sim::SimCommand,
    ) {
        let mut withheld = Vec::new();
        for offset in 0..ticks {
            let tick = START + offset;
            let mut command = command(offset);
            self.predict(tick, &mut command);
            if stall.contains(&offset) {
                withheld.push((tick, command));
            } else {
                for (tick, command) in withheld.drain(..) {
                    self.send_input(tick, &command);
                }
                self.send_input(tick, &command);
            }
            self.advance_projectiles();
            self.host_tick();
        }
        self.idle(START + ticks, 120);
    }

    /// Host tick on which the host pawn's active slot last became `slot`.
    fn host_switched_to(&self, slot: usize) -> u32 {
        self.host_active
            .windows(2)
            .rev()
            .find(|pair| pair[0].1 != slot && pair[1].1 == slot)
            .map(|pair| pair[1].0)
            .expect("the host applies the switch")
    }

    /// The host accepted every switch the client declared, and refused none.
    fn assert_switches_accepted(&self, count: u32) {
        let outcomes: Vec<(u32, bool)> = self
            .switch_outcomes
            .iter()
            .map(|&(_, id, accepted)| (id, accepted))
            .collect();
        let expected: Vec<(u32, bool)> = (0..count).map(|id| (id, true)).collect();
        assert_eq!(outcomes, expected, "every switch is accepted, in order");
    }
}

fn switch_to(slot: usize) -> sim::SimCommand {
    let mut command = neutral();
    command.select_slot = Some(slot);
    command
}

/// Stalls that hold the burst's start back until after the client switched:
/// one ending before the switch is made, so the switch reaches the host while
/// its burst is still firing, and one ending after it.
const BURST_STALLS: [Range<u32>; 2] = [8..12, 8..30];

// Regression: a switch rode Control and applied on arrival, so after a stall it
// cancelled the burst the client had already finished, and the host refused
// the HIT of each round it never minted.
#[test]
fn conditioned_burst_then_switch_inside_a_stall_completes_the_burst_then_switches() {
    const TAP: u32 = 10;
    // The burst's last round leaves at TAP + 6.
    const SWITCH: u32 = TAP + 7;
    for stall in BURST_STALLS {
        let mut fixture = Fixture::new(LinkConfig::perfect(), burst_rifle("press", 130.0));
        fixture.mirror_rejection_despawn = true;
        fixture.equip_second(&hitscan_rifle("press", 130.0));
        fixture.run_stalled(60, stall.clone(), |offset| match offset {
            TAP => stamped_start(START + TAP),
            SWITCH => switch_to(1),
            _ => neutral(),
        });
        let predicted: Vec<u8> = fixture
            .snapshots
            .iter()
            .map(|shot| shot.activation.shot_id.ordinal)
            .collect();
        assert_eq!(
            predicted,
            [0, 1, 2],
            "{stall:?}: the client fires its burst"
        );
        assert_host_fires_what_the_client_fired(&fixture);
        let last_round = fixture.authorized.last().unwrap().fire_tick;
        assert!(
            fixture.host_switched_to(1) > last_round,
            "{stall:?}: the switch applies after the burst's last round"
        );
        fixture.assert_switches_accepted(1);
    }
}

// Regression: a switch made after a charged release overtook the stalled
// release and cancelled the charge, so the host never fired the shot the
// client predicted.
#[test]
fn conditioned_charged_release_then_switch_inside_a_stall_fires_the_charge_then_switches() {
    const RELEASE: u32 = 40;
    const SWITCH: u32 = RELEASE + 2;
    let mut fixture = Fixture::new(LinkConfig::perfect(), descriptor(false, true, 1, "press"));
    fixture.mirror_rejection_despawn = true;
    fixture.equip_second(&hitscan_rifle("press", 130.0));
    let start = token(START, ActivationLane::Secondary);
    fixture.run_stalled(70, 35..60, |offset| match offset {
        0 => held(start.lane, true),
        RELEASE => {
            let mut release = neutral();
            release.activation.release = Some(ActivationRelease {
                token: start,
                release_tick: START + RELEASE,
            });
            release
        }
        SWITCH => switch_to(1),
        offset if offset < RELEASE => held(start.lane, false),
        _ => neutral(),
    });
    assert_eq!(fixture.accepted(start), 1);
    assert_eq!(
        fixture.snapshot_ticks,
        [START + RELEASE],
        "the client fires its charge on release"
    );
    assert!(
        !fixture.cancelled(start),
        "the switch never cancels the charge"
    );
    assert_host_fires_what_the_client_fired(&fixture);
    let charged_shot = fixture.authorized.last().unwrap().fire_tick;
    assert!(
        fixture.host_switched_to(1) > charged_shot,
        "the switch applies after the charged shot"
    );
    fixture.assert_switches_accepted(1);
}

#[test]
fn same_slot_resync_preserves_active_charge_and_burst() {
    const RESYNC: u32 = START + 2;
    const RELEASE: u32 = START + 40;
    for charged in [false, true] {
        let mut descriptor = if charged {
            descriptor(false, true, 1, "press")
        } else {
            burst_rifle("press", 130.0)
        };
        descriptor.lower_ms = 600;
        descriptor.raise_ms = 600;
        let mut fixture = Fixture::new(LinkConfig::perfect(), descriptor);
        let lane = if charged {
            ActivationLane::Secondary
        } else {
            ActivationLane::Primary
        };
        let start = token(START, lane);
        let mut checked_active_resync = false;
        for tick in START..START + 70 {
            if tick == RESYNC {
                // The owner still holds slot 0; a lagged projection names another.
                fixture.declare_switch(SwitchDeclaration::resync(0), tick);
            }
            let command = if tick == RELEASE && charged {
                let mut release = neutral();
                release.activation.release = Some(ActivationRelease {
                    token: start,
                    release_tick: RELEASE,
                });
                release
            } else if tick == START || (charged && tick < RELEASE) {
                held(lane, tick == START)
            } else {
                neutral()
            };
            fixture.step(tick, command);
            if fixture
                .resolved_commands
                .last()
                .is_some_and(|(_, resolved)| resolved.client_tick == RESYNC)
            {
                let registry = fixture.host.borrow();
                let weapon = registry
                    .get_component::<WeaponComponent>(fixture.host_actors.weapon)
                    .unwrap();
                assert!(
                    weapon.state.activation_cursor().is_some(),
                    "charged={charged}: same-slot acceptance preserves the live activation"
                );
                assert_eq!(fixture.host_active.last().unwrap().1, 0);
                checked_active_resync = true;
            }
        }
        fixture.idle(START + 70, 120);
        assert!(
            checked_active_resync,
            "the timed resolver applied the resync"
        );
        assert_eq!(fixture.sent_switches.len(), 1);
        fixture.assert_switches_accepted(1);
        assert_eq!(fixture.accepted(start), 1);
        assert!(!fixture.cancelled(start));
        assert_eq!(fixture.snapshots.len(), if charged { 1 } else { 3 });
        assert_host_fires_what_the_client_fired(&fixture);
        assert!(fixture.host_active.iter().all(|(_, slot)| *slot == 0));
    }
}

/// A drop-capable weapon descriptor: touchable, so the touch stage can place it.
pub(super) fn touchable(canonical_name: &str) -> postretro_entities::EntityTypeDescriptor {
    postretro_entities::EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(canonical_name.to_owned()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: None,
        weapon_speed: None,
        touchable: Some(postretro_foundation::TouchableDescriptor {
            mode: postretro_foundation::TouchMode::Press,
            radius: 0.3,
            ..postretro_foundation::TouchableDescriptor::default()
        }),
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

/// A floor under the pawn's capsule (centred on its origin) that the touch stage
/// can drop onto.
pub(super) fn floor() -> crate::collision::CollisionWorld {
    // Just below the capsule: half height 0.8 plus radius 0.4.
    const FLOOR: f32 = -1.25;
    crate::collision::CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-100.0, FLOOR, -100.0),
            Vec3::new(100.0, FLOOR, -100.0),
            Vec3::new(100.0, FLOOR, 100.0),
            Vec3::new(-100.0, FLOOR, 100.0),
        ],
        vec![[0, 1, 2], [0, 2, 3]],
    )
}

/// Slot 0 a hitscan rifle, slot 1 a second one the client holds.
fn two_rifles_on_a_floor() -> (Fixture, EntityId) {
    let mut fixture = Fixture::new(LinkConfig::perfect(), hitscan_rifle("press", 130.0));
    fixture.mirror_rejection_despawn = true;
    fixture.world = floor();
    fixture.descriptors = vec![touchable("conditioned-second")];
    let second = fixture.equip_second(&hitscan_rifle("press", 130.0));
    // Hold slot 1 on a clean link before the stall.
    fixture.step(START - 20, switch_to(1));
    fixture.idle(START - 19, 19);
    assert_eq!(fixture.host_active.last().unwrap().1, 1);
    (fixture, second)
}

const PRESS: u32 = 10;
const SWITCH_BACK: u32 = PRESS + 2;
const FIRE: u32 = SWITCH_BACK + 2;

/// Press on slot 1, switch to slot 0, fire slot 0: all inside one stall.
fn press_switch_fire(fixture: &mut Fixture, press: impl Fn(&mut sim::SimCommand)) {
    fixture.run_stalled(40, 8..30, |offset| match offset {
        PRESS => {
            let mut command = neutral();
            press(&mut command);
            command
        }
        SWITCH_BACK => switch_to(0),
        FIRE => stamped_start(START + FIRE),
        _ => neutral(),
    });
    let fired: Vec<EntityId> = fixture.authorized.iter().map(|shot| shot.weapon).collect();
    assert_eq!(
        fired,
        [fixture.host_actors.weapon],
        "slot 0 fires its one shot"
    );
    assert_host_fires_what_the_client_fired(fixture);
    assert!(
        fixture
            .outcomes
            .iter()
            .all(|outcome| !matches!(outcome, wire::ActivationOutcome::InitiationRejected { .. })),
        "nothing is refused"
    );
    fixture.assert_switches_accepted(2);
}

// Regression: a switch overtook a drop pressed before it, so the touch stage,
// which drops the active slot, dropped the switched-to weapon instead.
#[test]
fn conditioned_drop_then_switch_then_fire_inside_a_stall_drops_the_pressed_slot() {
    let (mut fixture, second) = two_rifles_on_a_floor();
    press_switch_fire(&mut fixture, |command| command.movement.drop_pressed = true);
    let inventory = fixture
        .host
        .borrow()
        .get_component::<Inventory>(fixture.host_actors.pawn)
        .unwrap()
        .clone();
    assert_eq!(
        inventory.wieldables[1], None,
        "slot 1's weapon is the one dropped"
    );
    assert_eq!(inventory.wieldables[0], Some(fixture.host_actors.weapon));
    assert!(
        fixture
            .host
            .borrow()
            .get_component::<postretro_entities::components::touchable::TouchableComponent>(second)
            .is_ok(),
        "the dropped weapon lies in the world"
    );
    assert_eq!(inventory.active_slot, 0);
}

// Regression: the host repointed at begin and dropped the incoming weapon
// while its owner still held the outgoing weapon through a non-zero lower.
#[test]
fn conditioned_drop_mid_lower_releases_outgoing_and_holds_switch_target() {
    let (mut fixture, outgoing) = two_rifles_on_a_floor();
    fixture.up = PacketConditioner::new(mandated_link());
    let mut down = mandated_link();
    down.seed ^= 0x5a5a;
    fixture.down = PacketConditioner::new(down);
    for (registry, pawn) in [
        (&fixture.host, fixture.host_actors.pawn),
        (&fixture.local, fixture.local_actors.pawn),
    ] {
        let mut registry = registry.borrow_mut();
        let weapon = registry
            .get_component::<Inventory>(pawn)
            .unwrap()
            .wieldables[1]
            .unwrap();
        let Ok(ComponentValue::Weapon(component)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        else {
            panic!("outgoing slot has a weapon");
        };
        component.lower_ms = 200;
    }
    fixture.run_stalled(40, 0..0, |offset| match offset {
        5 => switch_to(0),
        8 => {
            let mut command = neutral();
            command.movement.drop_pressed = true;
            command
        }
        _ => neutral(),
    });
    let registry = fixture.host.borrow();
    let inventory = registry
        .get_component::<Inventory>(fixture.host_actors.pawn)
        .unwrap();
    assert_eq!(
        inventory.wieldables[1], None,
        "the weapon in hand was dropped"
    );
    assert_eq!(inventory.active_slot, 0, "drop lands on the pending target");
    assert_eq!(inventory.switch_target, None);
    assert_eq!(
        registry
            .get_component::<WeaponComponent>(outgoing)
            .unwrap()
            .state,
        postretro_entities::components::wieldable_state::WieldableState::Idle
    );
    drop(registry);
    fixture.assert_switches_accepted(2);
}

/// A rifle with a small magazine, a 50 ms reload from the pawn's reserve and an
/// instant switch.
fn reloading_rifle() -> WeaponDescriptor {
    serde_json::from_value::<WeaponDescriptor>(json!({
        "damage": 10, "range": 96, "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 130, "steps": [{ "kind": "shot" }] },
        "ammo": { "resource": { "kind": "resource", "name": "rounds" }, "magazine": 4, "reserve": 0,
            "reloadMs": 50 },
        "lowerMs": 0, "raiseMs": 0,
    }))
    .expect("reloading rifle fixture parses")
    .validate()
    .expect("reloading rifle fixture validates")
}

// The same for a reload: the press reaches slot 1's weapon, and the switch
// away from it waits for the press.
#[test]
fn conditioned_reload_then_switch_then_fire_inside_a_stall_reloads_the_pressed_slot() {
    let mut fixture = Fixture::new(LinkConfig::perfect(), hitscan_rifle("press", 130.0));
    fixture.mirror_rejection_despawn = true;
    let second = fixture.equip_second(&reloading_rifle());
    {
        let mut host = fixture.host.borrow_mut();
        host.set_component(
            fixture.host_actors.pawn,
            postretro_entities::AmmoReserve::new(),
        )
        .expect("host pawn takes an ammo reserve");
        // Post-spawn reserve writes route through the grant chokepoint.
        postretro_entities::components::grant::grant_resource(
            &mut host,
            fixture.host_actors.pawn,
            "rounds",
            100.0,
        );
    }
    // On a clean link: hold slot 1 and spend a round so its reload has work.
    fixture.step(START - 30, switch_to(1));
    fixture.idle(START - 29, 9);
    fixture.step(START - 20, stamped_start(START - 20));
    fixture.idle(START - 19, 19);
    assert_eq!(fixture.host_active.last().unwrap().1, 1);
    assert_eq!(fixture.authorized.len(), 1, "slot 1 spends a round");
    fixture.authorized.clear();
    fixture.snapshots.clear();
    press_switch_fire(&mut fixture, |command| command.reload = true);
    let started: Vec<(u32, EntityId)> = fixture
        .reloads
        .iter()
        .filter(|(_, _, outcome)| *outcome == sim::ReloadOutcome::Started)
        .map(|&(tick, weapon, _)| (tick, weapon))
        .collect();
    let [(reloaded_at, reloaded)] = started.as_slice() else {
        panic!("one reload starts: {:?}", fixture.reloads);
    };
    assert_eq!(*reloaded, second, "slot 1's weapon reloads");
    assert!(
        *reloaded_at < fixture.host_switched_to(0),
        "the reload reaches slot 1 before the switch away from it"
    );
}

// On a clean link a switch adds no latency: it applies on the host tick that
// resolves the command it was made on.
#[test]
fn conditioned_switch_with_nothing_older_pending_applies_on_its_own_tick() {
    const SWITCH: u32 = 10;
    let mut fixture = Fixture::new(LinkConfig::perfect(), hitscan_rifle("press", 130.0));
    fixture.equip_second(&hitscan_rifle("press", 130.0));
    fixture.run_stalled(30, 0..0, |offset| match offset {
        SWITCH => switch_to(1),
        _ => neutral(),
    });
    let resolved_at = fixture
        .resolved_commands
        .iter()
        .find(|(_, resolved)| resolved.client_tick == START + SWITCH)
        .map(|(tick, _)| *tick)
        .expect("the switch's command resolves");
    assert_eq!(fixture.host_switched_to(1), resolved_at);
    fixture.assert_switches_accepted(1);
}

// A switch stamped further ahead of the client's newest command than any
// legitimate lead is refused, in order, and never touches the inventory.
#[test]
fn conditioned_switch_with_a_malformed_tick_is_refused_without_switching() {
    let mut fixture = Fixture::new(LinkConfig::perfect(), hitscan_rifle("press", 130.0));
    fixture.equip_second(&hitscan_rifle("press", 130.0));
    fixture.idle(START, 10);
    let newest = START + 9;
    for (declaration_id, slot, client_tick) in [(0, 1, newest + 1), (1, 0, newest + 100_000)] {
        fixture.send_switch_declaration(wire::ClientSwitchDeclaration {
            declaration_id,
            slot,
            client_tick,
            kind: postretro_net::wire::SwitchDeclarationKind::Switch,
            lower_ms: 0,
            raise_ms: 0,
        });
    }
    fixture.idle(START + 10, 30);
    let outcomes: Vec<(u32, bool)> = fixture
        .switch_outcomes
        .iter()
        .map(|&(_, id, accepted)| (id, accepted))
        .collect();
    assert_eq!(outcomes, [(0, true), (1, false)]);
    assert_eq!(
        fixture.host_active.last().unwrap().1,
        1,
        "the well-formed switch applies; the malformed one leaves slot 1 held"
    );
}

/// The owner-private projection names the host's active slot about a round
/// trip late.
const RESYNC_PROJECTION_LAG_TICKS: usize = 12;

impl Fixture {
    /// One client tick under the active-slot re-sync: predict `command`,
    /// project the host's active slot `RESYNC_PROJECTION_LAG_TICKS` late,
    /// observe through the production reader, and declare as production does.
    /// Returns the slot re-declared on this tick.
    fn resync_tick(
        &mut self,
        resync: &mut crate::client_weapon::ActiveSlotResync,
        tick: u32,
        mut command: sim::SimCommand,
    ) -> Option<usize> {
        self.predict(tick, &mut command);
        self.projection.cooldown = self
            .host_active
            .iter()
            .rev()
            .nth(RESYNC_PROJECTION_LAG_TICKS)
            .map(|&(_, slot)| weapon::SlotSample { slot, value: 0.0 });
        let observation = crate::client_weapon::ActiveSlotResyncObservation::read(
            &self.local.borrow(),
            self.local_actors.pawn,
            (self.next_switch_id as usize) > self.switch_outcomes.len(),
            self.projection.agreed_slot(),
        )
        .expect("the local pawn holds a weapon");
        let declared = resync.observe(observation, DT);
        if let Some(slot) = declared {
            self.declare_switch(SwitchDeclaration::resync(slot), tick);
        }
        self.send_input(tick, &command);
        self.advance_projectiles();
        self.host_tick();
        declared
    }

    fn local_inventory(&self) -> Inventory {
        self.local
            .borrow()
            .get_component::<Inventory>(self.local_actors.pawn)
            .unwrap()
            .clone()
    }

    /// Point the host pawn at `slot` without a switch: the divergence the
    /// re-sync exists to repair.
    pub(super) fn diverge_host_active_slot(&mut self, slot: usize) {
        let mut host = self.host.borrow_mut();
        let mut inventory = host
            .get_component::<Inventory>(self.host_actors.pawn)
            .unwrap()
            .clone();
        inventory.active_slot = slot;
        host.set_component(self.host_actors.pawn, inventory)
            .unwrap();
    }
}

// Regression: after a level change the host restored a carried selection the
// client never composed, so the host held one weapon while its owner held
// another, and nothing re-converged them: pressing the held weapon's key sends
// no switch. The client's re-sync safety net declares the slot it holds once
// the host's projection has named another for a full window; the host
// converges to it and the detector then stays quiet.
#[test]
fn conditioned_host_active_slot_divergence_converges_on_the_client_selection() {
    let mut fixture = Fixture::new(LinkConfig::perfect(), hitscan_rifle("press", 130.0));
    fixture.equip_second(&hitscan_rifle("press", 130.0));
    fixture.diverge_host_active_slot(1);
    assert_eq!(fixture.local_inventory().active_slot, 0);

    let mut resync = crate::client_weapon::ActiveSlotResync::default();
    let declared: Vec<usize> = (0..240)
        .filter_map(|offset| fixture.resync_tick(&mut resync, START + offset, neutral()))
        .collect();

    assert_eq!(
        declared,
        vec![0],
        "one re-declaration of the client's own slot"
    );
    fixture.assert_switches_accepted(1);
    assert_eq!(
        fixture.host_active.last().unwrap().1,
        0,
        "the host converged"
    );
    let inventory = fixture.local_inventory();
    assert_eq!(inventory.active_slot, 0, "the client never changed hands");
    assert_eq!(inventory.switch_target, None);
}

// Regression: the re-sync treated a retained `switch_origin` as a switch in
// flight. An accepted switch leaves it set until the next one, so after the
// player's first switch the detector reset every tick and a later divergence
// never re-converged.
#[test]
fn conditioned_active_slot_resync_fires_after_an_accepted_switch() {
    const DIVERGE: u32 = 120;
    let mut fixture = Fixture::new(LinkConfig::perfect(), hitscan_rifle("press", 130.0));
    fixture.equip_second(&hitscan_rifle("press", 130.0));

    let mut resync = crate::client_weapon::ActiveSlotResync::default();
    let mut declared = Vec::new();
    for offset in 0..DIVERGE {
        let command = if offset == 0 { switch_to(1) } else { neutral() };
        declared.extend(fixture.resync_tick(&mut resync, START + offset, command));
    }
    assert!(
        declared.is_empty(),
        "a settled switch is no divergence: {declared:?}"
    );
    fixture.assert_switches_accepted(1);
    let settled = fixture.local_inventory();
    assert_eq!(settled.active_slot, 1);
    assert_eq!(
        settled.switch_origin,
        Some(0),
        "an accepted switch keeps its origin, the state the old gate misread"
    );

    fixture.diverge_host_active_slot(0);
    let mut first_declaration = None;
    for offset in DIVERGE..DIVERGE + 240 {
        if let Some(slot) = fixture.resync_tick(&mut resync, START + offset, neutral()) {
            first_declaration.get_or_insert(offset);
            declared.push(slot);
        }
    }

    assert_eq!(
        declared,
        vec![1],
        "one re-declaration of the client's own slot"
    );
    let window_ticks = (crate::client_weapon::ACTIVE_SLOT_RESYNC_WINDOW_SECS / DT) as u32;
    assert!(
        first_declaration.unwrap() >= DIVERGE + window_ticks,
        "only after a full window of mismatch"
    );
    fixture.assert_switches_accepted(2);
    assert_eq!(
        fixture.host_active.last().unwrap().1,
        1,
        "the host converged"
    );
    assert_eq!(fixture.local_inventory().active_slot, 1);
}

impl Fixture {
    /// Drive client ticks `START..START + ticks` with `command(offset)` over
    /// the real renet link, losing the uplink datagram flushed on `lost_at`:
    /// the one carrying that tick's switch declaration and command. renet
    /// resends them on the next flush. Then idle.
    fn run_with_lost_uplink(
        &mut self,
        ticks: u32,
        lost_at: u32,
        command: impl Fn(u32) -> sim::SimCommand,
    ) {
        for offset in 0..ticks {
            self.cut_up = offset == lost_at;
            self.step(START + offset, command(offset));
        }
        self.cut_up = false;
        assert!(self.cut_up_packets > 0, "the switch's datagram was lost");
        self.idle(START + ticks, 60);
    }

    /// The host tick that resolved the command stamped `client_tick`.
    fn resolved_on(&self, client_tick: u32) -> u32 {
        self.resolved_commands
            .iter()
            .find(|(_, resolved)| resolved.client_tick == client_tick)
            .map(|(tick, _)| *tick)
            .expect("the command resolves")
    }
}

// A switch and a start stamped after it share one ordered Input stream, so a
// loss on the switch's datagram holds the start behind the resent switch: the
// start fires from the switched-to weapon (P4). On Control the switch waited
// out its own resend while the start went ahead on Input.
#[test]
fn conditioned_lost_switch_datagram_still_resolves_before_a_later_start() {
    const SWITCH: u32 = 10;
    const FIRE: u32 = SWITCH + 1;
    let mut fixture = Fixture::new(LinkConfig::perfect(), hitscan_rifle("press", 130.0));
    fixture.mirror_rejection_despawn = true;
    let second = fixture.equip_second(&hitscan_rifle("press", 130.0));
    fixture.run_with_lost_uplink(30, SWITCH, |offset| match offset {
        SWITCH => switch_to(1),
        FIRE => stamped_start(START + FIRE),
        _ => neutral(),
    });
    let fired: Vec<EntityId> = fixture.authorized.iter().map(|shot| shot.weapon).collect();
    assert_eq!(fired, [second], "the later start fires from slot 1");
    assert_host_fires_what_the_client_fired(&fixture);
    assert!(
        fixture.host_switched_to(1) <= fixture.resolved_on(START + FIRE),
        "the switch applies no later than the start's own command resolves"
    );
    assert!(
        fixture.host_switched_to(1) <= fixture.authorized[0].fire_tick,
        "the switch applies before the start fires"
    );
    fixture.assert_switches_accepted(1);
}

// A forged start on the repoint tick is judged after the switch. Even a
// zero raise takes its first machine pass on the next client tick; the owner
// predicts no shot here, so the host must refuse it through the same boundary.
#[test]
fn conditioned_start_on_switch_tick_is_refused_by_raise_after_switch_across_loss() {
    const SWITCH: u32 = 10;
    let mut fixture = Fixture::new(LinkConfig::perfect(), hitscan_rifle("press", 130.0));
    fixture.equip_second(&hitscan_rifle("press", 130.0));
    fixture.run_with_lost_uplink(30, SWITCH, |offset| match offset {
        SWITCH => {
            let mut command = stamped_start(START + SWITCH);
            command.select_slot = Some(1);
            command
        }
        _ => neutral(),
    });
    assert!(
        fixture.authorized.is_empty(),
        "the raise refuses the forged start"
    );
    assert_eq!(
        fixture.accepted(token(START + SWITCH, ActivationLane::Primary)),
        0
    );
    assert!(rejected(
        &fixture,
        token(START + SWITCH, ActivationLane::Primary)
    ));
    assert_eq!(
        fixture.host_switched_to(1),
        fixture.resolved_on(START + SWITCH),
        "the switch applies in the resolution of its own command"
    );
    fixture.assert_switches_accepted(1);
}

// Switch outcomes ride the ordered Input stream back, so under the dev profile's
// loss and jitter they arrive in declaration order even with several switches in
// flight at once.
#[test]
fn conditioned_switch_outcomes_arrive_in_declaration_order_under_the_dev_profile() {
    /// A switch every few ticks: several declarations and outcomes in flight
    /// at once against the link's ~100-200 ms round trip.
    const PERIOD: u32 = 5;
    const SWITCH_TICKS: u32 = 120;
    for seed in [MANDATED_SEED, 0x1503, 0x1504, 0x1505] {
        let link = LinkConfig {
            seed,
            ..mandated_link()
        };
        let mut fixture = Fixture::new(link, hitscan_rifle("press", 130.0));
        fixture.equip_second(&hitscan_rifle("press", 130.0));
        let lost_before = (fixture.up.dropped(), fixture.down.dropped());
        for offset in 0..SWITCH_TICKS {
            let command = if offset % PERIOD == 0 {
                switch_to(1 - fixture.local_inventory().active_slot)
            } else {
                neutral()
            };
            fixture.step(START + offset, command);
        }
        fixture.idle(START + SWITCH_TICKS, 120);
        let lost = (
            fixture.up.dropped() - lost_before.0,
            fixture.down.dropped() - lost_before.1,
        );
        assert!(
            lost.0 > 0 && lost.1 > 0,
            "seed {seed:#x}: the link loses datagrams both ways while switching: {lost:?}"
        );
        let declared: Vec<u32> = fixture
            .sent_switches
            .iter()
            .map(|switch| switch.declaration_id)
            .collect();
        let arrived: Vec<u32> = fixture
            .switch_outcomes
            .iter()
            .map(|&(_, id, _)| id)
            .collect();
        assert!(
            declared.len() >= 12,
            "seed {seed:#x}: several switches in quick succession: {declared:?}"
        );
        assert_eq!(
            arrived, declared,
            "seed {seed:#x}: one outcome per declaration, in declaration order"
        );
    }
}
