// What each pawn does with its active weapon: the host's records over its real
// fixed tick, and the records and accepts its clients receive.
// See: context/lib/networking.md §Combat authority

use postretro_foundation::ReloadStyle;
use postretro_model::clip_playback::{elapsed_over_ticks_ms, ran_out};
use postretro_net::wire::{WireWeaponAction, WireWeaponActionKind};

use super::*;

/// The fixture idles through every tick before it.
const PRESS: u32 = 90;

fn action(kind: WireWeaponActionKind, start_tick: u32, duration_ms: u32) -> WireWeaponAction {
    WireWeaponAction {
        kind,
        start_tick,
        duration_ms,
    }
}

fn put_away(start_tick: u32, duration_ms: u32) -> Option<WireWeaponAction> {
    Some(action(
        WireWeaponActionKind::PutAway,
        start_tick,
        duration_ms,
    ))
}

fn draw(start_tick: u32, duration_ms: u32) -> Option<WireWeaponAction> {
    Some(action(WireWeaponActionKind::Draw, start_tick, duration_ms))
}

fn reload(start_tick: u32, duration_ms: u32) -> Option<WireWeaponAction> {
    Some(action(
        WireWeaponActionKind::Reload,
        start_tick,
        duration_ms,
    ))
}

pub(in crate::host_activations::conditioned_tests) fn reloading(pressed: bool) -> sim::SimCommand {
    let mut command = neutral();
    command.reload = pressed;
    command
}

/// Leave the host's weapon in `slot` `missing` rounds short, reloading in `ms`.
pub(in crate::host_activations::conditioned_tests) fn short_weapon(
    fixture: &Fixture,
    slot: usize,
    style: ReloadStyle,
    ms: u32,
    missing: u32,
) {
    let weapon = fixture.host_weapon(slot);
    let mut registry = fixture.host.borrow_mut();
    let Ok(ComponentValue::Weapon(weapon)) =
        registry.get_component_value_mut(weapon, ComponentKind::Weapon)
    else {
        panic!("the slot holds a weapon")
    };
    weapon.magazine -= missing;
    let ammo = weapon.ammo.as_mut().unwrap();
    ammo.reload_style = style;
    ammo.reload_ms = ms;
}

/// Every change of one pawn's record, by the stamp of the tick that made it.
#[derive(Default)]
struct Watch(Vec<(u32, Option<WireWeaponAction>)>);

impl Watch {
    fn note(&mut self, fixture: &Fixture, pawn: EntityId, stamp: u32) {
        let recorded = fixture.receive.as_ref().unwrap().set.weapon_action(pawn);
        if self.0.last().and_then(|(_, last)| *last) != recorded {
            self.0.push((stamp, recorded));
        }
    }

    /// Step the client through `ticks` and watch its pawn on the host.
    fn run(
        &mut self,
        fixture: &mut Fixture,
        ticks: std::ops::Range<u32>,
        command: impl Fn(u32) -> sim::SimCommand,
    ) {
        for tick in ticks {
            let stamp = netcode::stamp_of_running_tick(fixture.tick);
            fixture.step(tick, command(tick));
            self.note(fixture, fixture.host_actors.pawn, stamp);
        }
    }
}

/// The stamp of the host tick that resolved the client's command `client_tick`.
fn applied(fixture: &Fixture, client_tick: u32) -> u32 {
    let (host_tick, _) = fixture
        .resolved_commands
        .iter()
        .find(|(_, resolved)| resolved.client_tick == client_tick)
        .expect("the host resolved the command");
    netcode::stamp_of_running_tick(*host_tick)
}

/// The stamps of the ticks that delivered an outcome `matching` one, each once.
fn delivered(fixture: &Fixture, matching: impl Fn(sim::ReloadOutcome) -> bool) -> Vec<u32> {
    let mut stamps: Vec<u32> = fixture
        .reloads
        .iter()
        .filter(|(_, _, outcome)| matching(*outcome))
        .map(|(host_tick, _, _)| netcode::stamp_of_running_tick(*host_tick))
        .collect();
    stamps.dedup();
    stamps
}

fn started(fixture: &Fixture) -> u32 {
    delivered(fixture, |outcome| outcome == sim::ReloadOutcome::Started)[0]
}

/// A peer that measures `action` in whole ticks from its start sees it run out
/// on the tick stamped `ended`, by the rule every peer shares.
fn assert_runs_out_at(action: Option<WireWeaponAction>, ended: u32) {
    let action = action.expect("an action ran");
    let ran = elapsed_over_ticks_ms(f64::from(ended - action.start_tick), DT);
    let half_tick = elapsed_over_ticks_ms(0.5, DT);
    assert!(
        ran_out(action.duration_ms, ran, DT) && ran <= f64::from(action.duration_ms) + half_tick,
        "{action:?} ended at {ended}, after {ran} ms"
    );
}

fn accepts(fixture: &Fixture) -> &netcode::ClientAccepts {
    let netcode::NetEndpoint::Client { time_sync, .. } =
        &fixture.receive.as_ref().unwrap().endpoint
    else {
        unreachable!("the receive endpoint is a client")
    };
    &time_sync.accepts
}

/// Declare a resync onto `slot`, which the client then already holds.
pub(in crate::host_activations::conditioned_tests) fn resync(
    fixture: &mut Fixture,
    slot: usize,
    tick: u32,
) {
    {
        let mut registry = fixture.local.borrow_mut();
        let mut inventory = registry
            .get_component::<Inventory>(fixture.local_actors.pawn)
            .unwrap()
            .clone();
        inventory.active_slot = slot;
        registry
            .set_component(fixture.local_actors.pawn, inventory)
            .unwrap();
    }
    fixture.declare_switch(SwitchDeclaration::resync(slot), tick);
}

#[test]
fn a_magazine_reload_is_one_record_from_its_first_tick_to_its_last() {
    let mut fixture = Fixture::with_switch_timing(150, 150, LinkConfig::perfect());
    short_weapon(&fixture, 0, ReloadStyle::Magazine, 500, 3);
    let mut watch = Watch::default();
    watch.run(&mut fixture, PRESS..PRESS + 60, |tick| {
        reloading(tick == PRESS)
    });

    let begun = started(&fixture);
    let ended = delivered(&fixture, |outcome| {
        matches!(outcome, sim::ReloadOutcome::Completed { .. })
    })[0];
    assert_eq!(watch.0, [(begun, reload(begun, 500)), (ended, None)]);
    assert_runs_out_at(watch.0[0].1, ended);
}

// 320 ms is no whole number of ticks: every shell after the first starts with
// what the one before it left over.
#[test]
fn each_shell_is_its_own_record_from_the_tick_it_begins_on() {
    let mut fixture = Fixture::with_switch_timing(150, 150, LinkConfig::perfect());
    short_weapon(&fixture, 0, ReloadStyle::PerShell, 320, 3);
    let mut watch = Watch::default();
    watch.run(&mut fixture, PRESS..PRESS + 90, |tick| {
        reloading(tick == PRESS)
    });

    let begun = started(&fixture);
    let loaded = delivered(&fixture, |outcome| outcome != sim::ReloadOutcome::Started);
    assert_eq!(loaded.len(), 3, "three rounds were missing");
    assert_eq!(
        watch.0,
        [
            (begun, reload(begun, 320)),
            (loaded[0], reload(loaded[0], 320)),
            (loaded[1], reload(loaded[1], 320)),
            (loaded[2], None),
        ]
    );
    for (shell, ended) in watch.0.iter().zip(loaded) {
        assert_runs_out_at(shell.1, ended);
    }
}

// The declared lower runs on through a re-target, the draw begins on the
// repoint, and the accept names the tick its own declaration applied on.
#[test]
fn a_retargeted_client_switch_records_one_put_away_then_the_draw() {
    let mut fixture = Fixture::with_switch_timing(600, 200, LinkConfig::perfect());
    let mut watch = Watch::default();
    watch.run(&mut fixture, 90..180, |tick| match tick {
        90 => selecting(1),
        95 => selecting(2),
        _ => neutral(),
    });

    let (lowered, repointed) = (applied(&fixture, 90), applied(&fixture, 125));
    assert_eq!(
        watch.0,
        [
            (lowered, put_away(lowered, 600)),
            (repointed, draw(repointed, 200)),
            (applied(&fixture, 137), None),
        ]
    );
    let accepted: Vec<_> = accepts(&fixture)
        .switches()
        .map(|accept| (accept.slot, accept.host_tick))
        .collect();
    assert_eq!(accepted, [(2_u8, applied(&fixture, 95))]);
}

#[test]
fn a_switch_half_declared_to_last_nothing_has_no_record() {
    for (lower_ms, raise_ms) in [(0, 200), (200, 0), (0, 0)] {
        let mut fixture = Fixture::with_switch_timing(lower_ms, raise_ms, LinkConfig::perfect());
        let mut watch = Watch::default();
        watch.run(&mut fixture, 90..140, |tick| {
            if tick == 90 { selecting(1) } else { neutral() }
        });
        let begun = applied(&fixture, 90);
        let expected = match (lower_ms, raise_ms) {
            (0, 200) => vec![(begun, draw(begun, 200)), (applied(&fixture, 102), None)],
            (200, 0) => vec![
                (begun, put_away(begun, 200)),
                (applied(&fixture, 101), None),
            ],
            _ => Vec::new(),
        };
        assert_eq!(watch.0, expected, "lower {lower_ms}, raise {raise_ms}");
        assert_eq!(fixture.host_selection_changes().len(), 1, "it did switch");
    }
}

// A resync puts nothing away and draws nothing, and leaves the reload it
// abandons on its paused timer. Switched back to, that reload shows once the
// draw is over, started as long ago as it has run.
#[test]
fn a_reload_a_resync_left_running_returns_after_the_draw_at_its_own_start() {
    let mut fixture = Fixture::with_switch_timing(200, 200, LinkConfig::perfect());
    short_weapon(&fixture, 0, ReloadStyle::Magazine, 3000, 3);
    let mut watch = Watch::default();
    watch.run(&mut fixture, PRESS..110, |tick| reloading(tick == PRESS));
    resync(&mut fixture, 1, 110);
    watch.run(&mut fixture, 110..360, |tick| {
        if tick == 130 { selecting(0) } else { neutral() }
    });

    let begun = started(&fixture);
    let resynced = applied(&fixture, 110);
    let (lowered, repointed) = (applied(&fixture, 130), applied(&fixture, 141));
    let raised = applied(&fixture, 153);
    let ended = delivered(&fixture, |outcome| {
        matches!(outcome, sim::ReloadOutcome::Completed { .. })
    })[0];
    let resumed = watch.0[4].1.expect("the reload returns");
    assert_eq!(
        watch.0,
        [
            (begun, reload(begun, 3000)),
            (resynced, None),
            (lowered, put_away(lowered, 200)),
            (repointed, draw(repointed, 200)),
            (raised, reload(resumed.start_tick, 3000)),
            (ended, None),
        ]
    );
    assert!(
        resumed.start_tick > begun && raised - resumed.start_tick >= resynced - begun,
        "it goes on from where the resync left it: {resumed:?} at {raised}"
    );
    assert_runs_out_at(Some(resumed), ended);
    assert_eq!(
        accepts(&fixture).switches().next().unwrap().host_tick,
        resynced
    );
}

#[test]
fn a_dropped_weapon_takes_its_reload_record_with_it() {
    let mut fixture = Fixture::with_switch_timing(150, 150, LinkConfig::perfect());
    short_weapon(&fixture, 0, ReloadStyle::Magazine, 3000, 3);
    let mut watch = Watch::default();
    watch.run(&mut fixture, PRESS..150, |tick| {
        let mut command = reloading(tick == PRESS);
        command.drop_pressed = tick == 110;
        command.movement.drop_pressed = tick == 110;
        command
    });
    let begun = started(&fixture);
    assert_eq!(
        watch.0,
        [(begun, reload(begun, 3000)), (applied(&fixture, 110), None)]
    );
}

// Death ends no action of its own: the record goes on naming what the weapon's
// state says.
#[test]
fn a_dead_pawns_record_follows_its_weapon_state() {
    let mut fixture = Fixture::with_switch_timing(150, 150, LinkConfig::perfect());
    short_weapon(&fixture, 0, ReloadStyle::Magazine, 1000, 3);
    let weapon = fixture.host_weapon(0);
    for tick in PRESS..PRESS + 90 {
        if tick == PRESS + 20 {
            for (registry, pawn) in [
                (&fixture.host, fixture.host_actors.pawn),
                (&fixture.local, fixture.local_actors.pawn),
            ] {
                let mut dead = health(None);
                dead.current = 0.0;
                registry.borrow_mut().set_component(pawn, dead).unwrap();
            }
        }
        let stamp = netcode::stamp_of_running_tick(fixture.tick);
        fixture.step(tick, reloading(tick == PRESS));
        let recorded = fixture
            .receive
            .as_ref()
            .unwrap()
            .set
            .weapon_action(fixture.host_actors.pawn);
        let registry = fixture.host.borrow();
        let component = registry.get_component::<WeaponComponent>(weapon).unwrap();
        assert_eq!(
            recorded.is_some(),
            component.state.is_reload_activity(),
            "tick {tick}"
        );
        if let Some(recorded) = recorded {
            assert_eq!(
                (recorded.kind, recorded.duration_ms),
                (WireWeaponActionKind::Reload, 1000)
            );
            // The tick it began on counts as run.
            let shown = elapsed_over_ticks_ms(f64::from(stamp - recorded.start_tick + 1), DT);
            let ran = f64::from(component.state_total_ms - component.state_remaining_ms)
                + component.state_elapsed_sub_ms;
            assert!((shown - ran).abs() < 1.0, "tick {tick}: {shown} for {ran}");
        }
    }
    assert!(started(&fixture) < applied(&fixture, PRESS + 20));
}

// The host applies a tick's switches before its weapons run, so a reload begun
// on that very tick starts at the accept: at it is not before it.
#[test]
fn a_reload_begun_on_the_tick_a_switch_applies_starts_at_its_accept() {
    let mut fixture = Fixture::with_switch_timing(150, 150, LinkConfig::perfect());
    short_weapon(&fixture, 1, ReloadStyle::Magazine, 500, 3);
    fixture.idle(PRESS, 10);
    resync(&mut fixture, 1, 100);
    let mut watch = Watch::default();
    watch.run(&mut fixture, 100..120, |tick| reloading(tick == 100));
    let accept = accepts(&fixture).switches().next().unwrap().host_tick;
    assert_eq!(accept, applied(&fixture, 100));
    assert_eq!(watch.0, [(accept, reload(accept, 500))]);
}

// A shell that loads on the tick an accepted shot lands starts the next one
// first, and the shot cuts that one within the tick. So every shell a record
// names began before the accept that cut it.
#[test]
fn an_accepted_shot_cuts_only_shells_that_began_before_it() {
    let mut shared_a_tick = 0;
    for fire in 107..112 {
        let mut fixture = Fixture::with_switch_timing(150, 150, LinkConfig::perfect());
        short_weapon(&fixture, 0, ReloadStyle::PerShell, 320, 3);
        let mut watch = Watch::default();
        watch.run(&mut fixture, PRESS..130, |tick| {
            if tick == fire {
                held(ActivationLane::Primary, true)
            } else {
                reloading(tick == PRESS)
            }
        });
        let accept = accepts(&fixture)
            .activations()
            .next()
            .expect("the shot is accepted")
            .host_tick;
        assert_eq!(accept, applied(&fixture, fire));
        let (cut_at, after) = *watch.0.last().unwrap();
        assert_eq!((cut_at, after), (accept, None), "fired on {fire}");
        for (_, shell) in &watch.0[..watch.0.len() - 1] {
            assert!(shell.unwrap().start_tick < accept, "fired on {fire}");
        }
        let loaded = delivered(&fixture, |outcome| {
            outcome == sim::ReloadOutcome::ShellLoaded
        });
        shared_a_tick += usize::from(loaded.contains(&accept));
    }
    assert!(shared_a_tick > 0, "one shot lands as a shell loads");
}

// The listen host's own pawn has no declaration: its weapon state times both
// halves.
#[test]
fn the_host_players_own_switch_records_its_weapon_states() {
    let mut fixture = Fixture::with_switch_timing(150, 150, LinkConfig::perfect());
    let template = fixture.host_weapon(0);
    let host_pawn = {
        let mut registry = fixture.host.borrow_mut();
        let pawn = registry.local_player_pawn().unwrap();
        let mut component = registry
            .get_component::<WeaponComponent>(template)
            .unwrap()
            .clone();
        component.lower_ms = 200;
        component.raise_ms = 300;
        let mut inventory = Inventory::default();
        for slot in inventory.wieldables.iter_mut().take(2) {
            let weapon = registry.spawn(Transform::default());
            registry.set_component(weapon, component.clone()).unwrap();
            *slot = Some(weapon);
        }
        registry.set_component(pawn, inventory).unwrap();
        pawn
    };
    let mut watch = Watch::default();
    for tick in 90..140 {
        if tick == 95 {
            fixture.host_player_command = Some(selecting(1));
        }
        let stamp = netcode::stamp_of_running_tick(fixture.tick);
        fixture.step(tick, neutral());
        watch.note(&fixture, host_pawn, stamp);
    }
    let &[(lowered, _), (raised, _), (ready, _)] = watch.0.as_slice() else {
        panic!("a put-away, a draw, then nothing: {:?}", watch.0)
    };
    assert_eq!(
        watch.0,
        [
            (lowered, put_away(lowered, 200)),
            (raised, draw(raised, 300)),
            (ready, None),
        ]
    );
    assert_runs_out_at(watch.0[0].1, raised);
    assert_runs_out_at(watch.0[1].1, ready);
}

/// The distinct actions each of the pawn's peers received: its owner, then an
/// observer.
#[derive(Default)]
struct Received([Vec<Option<WireWeaponAction>>; 2]);

impl Received {
    fn note(&mut self, fixture: &Fixture) {
        let network = wire::NetworkId(fixture.pawn_network());
        let netcode::NetEndpoint::Client {
            replication: owner, ..
        } = &fixture.receive.as_ref().unwrap().endpoint
        else {
            unreachable!("the receive endpoint is a client")
        };
        let owner: &netcode::ClientReplication = owner;
        let observer = &fixture
            .switch_receive
            .as_ref()
            .unwrap()
            .observer
            .replication;
        for ((seen, peer), owned) in self.0.iter_mut().zip([owner, observer]).zip([true, false]) {
            let mut entities = peer.entity_network_ids().into_iter();
            let pawn = entities.find_map(|(entity, id)| (id == network).then_some(entity));
            let mut pawns = peer.presented_pawn_weapons();
            let Some(heard) = pawns.find(|shown| Some(shown.pawn) == pawn) else {
                continue;
            };
            assert_eq!(heard.own, owned);
            let action = heard.timeline.newest().unwrap().action;
            if seen.last().copied().flatten() != action {
                seen.push(action);
            }
        }
    }
}

#[test]
fn a_shipped_reload_reaches_its_owner_and_an_observer() {
    let mut fixture = Fixture::with_switch_timing(150, 150, mandated_link());
    let reload_ms = {
        let weapon = fixture.host_weapon(0);
        let mut registry = fixture.host.borrow_mut();
        let Ok(ComponentValue::Weapon(weapon)) =
            registry.get_component_value_mut(weapon, ComponentKind::Weapon)
        else {
            panic!("the slot holds a weapon")
        };
        weapon.magazine -= 1;
        weapon.ammo.as_ref().unwrap().reload_ms
    };
    let mut received = Received::default();
    for tick in PRESS..PRESS + reload_ms / 16 + 90 {
        fixture.step(tick, reloading(tick == PRESS));
        received.note(&fixture);
    }
    let sent = [reload(started(&fixture), reload_ms), None];
    for seen in &received.0 {
        assert_eq!(seen.as_slice(), sent);
    }
}

#[test]
fn a_clients_switch_reaches_its_owner_and_an_observer() {
    let mut fixture = Fixture::with_switch_timing(600, 600, mandated_link());
    let mut watch = Watch::default();
    let mut received = Received::default();
    for tick in 90..240 {
        watch.run(&mut fixture, tick..tick + 1, |tick| {
            if tick == 90 { selecting(1) } else { neutral() }
        });
        received.note(&fixture);
    }
    let sent: Vec<_> = watch.0.iter().map(|(_, action)| *action).collect();
    let kinds: Vec<_> = sent.iter().map(|sent| sent.map(|sent| sent.kind)).collect();
    assert_eq!(
        kinds,
        [
            Some(WireWeaponActionKind::PutAway),
            Some(WireWeaponActionKind::Draw),
            None
        ]
    );
    for seen in &received.0 {
        assert_eq!(*seen, sent);
    }
}
