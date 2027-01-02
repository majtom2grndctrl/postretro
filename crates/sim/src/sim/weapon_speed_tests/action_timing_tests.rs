// Switches and reloads of a player whose speeds read live stats, timed through
// whole authoritative ticks: when a stat write counts, what a running action
// keeps, and whose stat a weapon that changed hands follows.
// See: context/lib/scripting.md §11 (Adopters) · context/lib/entity_model.md §2 (Weapon state)

use postretro_entities::{AmmoReserve, NpcEquipmentRequest, NpcEquipmentRequestKind};
use postretro_foundation::{ActivationLane, ActivationToken, IrNode};

use super::super::tests::sim_command;
use super::*;
use crate::scripting::builtins::wieldable_inventory::{acquire_wieldable_at, release_wieldable};

const HANDS: &str = "skills.quickHands";
const LOADER: &str = "skills.quickReload";

/// `read(slot).plus(1)`: a stat of 0 is speed 1.
pub(super) fn skill(name: &str) -> NumberOrIr {
    expr(IrNode::Add {
        a: Box::new(input(name)),
        b: Box::new(constant(1.0)),
    })
}

fn skilled() -> Option<WeaponSpeedDescriptor> {
    speeds(Some(skill(HANDS)), Some(skill(LOADER)))
}

/// `[lower, raise, reload]` in authored milliseconds.
type Baseline = [u32; 3];

/// A held trigger fires every 100 ms; a magazine holds six rounds.
pub(super) fn weapon(name: &str, baseline: Baseline, reload_style: &str) -> EntityTypeDescriptor {
    timed_weapon(name, baseline, reload_style, 100.0)
}

fn timed_weapon(
    name: &str,
    [lower_ms, raise_ms, reload_ms]: Baseline,
    reload_style: &str,
    recovery_ms: f32,
) -> EntityTypeDescriptor {
    let mut descriptor = rifle();
    descriptor.canonical_name = Some(name.to_string());
    descriptor.weapon = Some(
        serde_json::from_value(json!({
            "damage": 5, "range": 20, "resolution": "hitscan",
            "primary": {
                "trigger": "hold", "recoveryMs": recovery_ms, "steps": [{"kind": "shot"}],
            },
            "lowerMs": lower_ms, "raiseMs": raise_ms,
            "ammo": {
                "resource": { "kind": "resource", "name": "rounds" },
                "magazine": 6, "reserve": 600,
                "reloadMs": reload_ms, "reloadStyle": reload_style,
            },
        }))
        .unwrap(),
    );
    descriptor
}

/// Machine passes an action of `ms` runs for, counting the one that begins it.
pub(super) fn passes(ms: u32) -> u32 {
    wieldable_equip_ticks(ms, DT)
}

/// What one tick's player command asks for.
#[derive(Clone, Copy, Default)]
pub(super) struct Press {
    select: Option<usize>,
    reload: bool,
    fire: bool,
}

const IDLE: Press = Press {
    select: None,
    reload: false,
    fire: false,
};
const RELOAD: Press = Press {
    reload: true,
    ..IDLE
};
const FIRE: Press = Press { fire: true, ..IDLE };

fn select(slot: usize) -> Press {
    Press {
        select: Some(slot),
        ..IDLE
    }
}

/// A host with a local player in seat 0 carrying `weapons`, one per slot, and
/// any other descriptors a test adds.
pub(super) struct Host {
    pub(super) ctx: ScriptCtx,
    pub(super) pawn: EntityId,
    ai: postretro_ai::AiRuntime,
    input_tick: u32,
    /// The pawn's weapons by the slot they spawned in.
    weapons: Vec<EntityId>,
}

/// Every field a switch or reload times itself by, for one tick.
#[derive(Debug, PartialEq)]
struct Snapshot {
    active_slot: usize,
    switch: (Option<usize>, Option<u32>),
    weapons: Vec<(WieldableState, [u32; 3], u64, u32)>,
}

impl Host {
    fn new(weapon_speed: Option<WeaponSpeedDescriptor>, weapons: &[EntityTypeDescriptor]) -> Self {
        Self::with(weapon_speed, weapons, Vec::new())
    }

    pub(super) fn with(
        weapon_speed: Option<WeaponSpeedDescriptor>,
        weapons: &[EntityTypeDescriptor],
        others: Vec<EntityTypeDescriptor>,
    ) -> Self {
        let mut owner = player(weapon_speed);
        owner.inventory = Some(InventoryDescriptor {
            quick_melee: Default::default(),
            loadout: weapons
                .iter()
                .map(|weapon| weapon.canonical_name.clone().unwrap())
                .collect(),
            slots: None,
            when_full: Default::default(),
        });
        let mut descriptors = vec![owner];
        descriptors.extend(weapons.iter().cloned());
        descriptors.extend(others);
        let ctx = session(descriptors);
        {
            let mut table = ctx.slot_table.borrow_mut();
            for name in [HANDS, LOADER] {
                table.insert(name.to_string(), slot(0.0, true)).unwrap();
            }
        }
        WeaponSpeeds::install(&ctx);
        let pawn = spawn_player(&ctx);
        ctx.registry.borrow_mut().bind_pawn_seat(pawn, Seat(0));
        ctx.registry
            .borrow_mut()
            .mark_local_player_pawn(pawn)
            .unwrap();
        let weapons = {
            let registry = ctx.registry.borrow();
            let inventory = registry.get_component::<Inventory>(pawn).unwrap();
            (0..weapons.len())
                .map(|slot| inventory.wieldables[slot].unwrap())
                .collect()
        };
        Self {
            ctx,
            pawn,
            ai: postretro_ai::AiRuntime::deciding_every_tick(),
            input_tick: 0,
            weapons,
        }
    }

    fn set_skill(&self, name: &str, seat: Seat, value: f32) {
        write_skill(&self.ctx, name, seat, value);
    }

    /// One authoritative tick with the real AI. `mid_tick` runs after the tick
    /// start and before the AI and the weapon commands; `on_impact` is the
    /// tick's impact hook.
    pub(super) fn tick_with(
        &mut self,
        press: Press,
        mut mid_tick: impl FnMut(&mut EntityRegistry),
        on_impact: impl FnMut(&mut EntityRegistry),
    ) {
        let descriptors = self.ctx.data_registry.borrow().entities.clone();
        let mut command = sim_command(press.fire, press.reload);
        command.input_tick = self.input_tick;
        // The input layer asks again each tick a held trigger is refused.
        command.activation.initiation = press.fire.then_some(ActivationToken {
            start_tick: self.input_tick,
            lane: ActivationLane::Primary,
        });
        self.input_tick += 1;
        command.select_slot = press.select;
        let mut run_ai = ai_stage(postretro_ai::test_tick_runner!(&mut self.ai));
        simulate_tick_with_presentation_aim(
            self.ctx.registry.clone(),
            &CollisionWorld::new(),
            &HitZoneStore::new(),
            None,
            EnvironmentView::level_only(0.0),
            false,
            0.0,
            (0.0, 0.0),
            &mut ProgressTracker::new(),
            |registry: &mut EntityRegistry, dt, step: AiStep<'_>, host: &mut SimAiHost<'_>| {
                mid_tick(registry);
                run_ai(registry, dt, step, host)
            },
            &[],
            &mut MoverTickStateTable::default(),
            &[],
            &command,
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            DT,
            &mut TouchSystem::default(),
            &mut assist::AssistState::default(),
            &descriptors,
            0,
            &FactionRegistry::default(),
            &RefCell::new(FactionSentimentState::default()),
            &Default::default(),
            None,
            &Default::default(),
            None,
            |_, _, _| {},
            on_impact,
            TimingGate::OFF,
        );
    }

    fn tick(&mut self, press: Press) {
        self.tick_with(press, |_| {}, |_| {});
    }

    pub(super) fn idle(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.tick(IDLE);
        }
    }

    fn inventory(&self) -> Inventory {
        let registry = self.ctx.registry.borrow();
        registry
            .get_component::<Inventory>(self.pawn)
            .unwrap()
            .clone()
    }

    fn weapon(&self, slot: usize) -> WeaponComponent {
        let registry = self.ctx.registry.borrow();
        registry
            .get_component::<WeaponComponent>(self.weapons[slot])
            .unwrap()
            .clone()
    }

    fn state(&self, slot: usize) -> (WieldableState, u32) {
        let weapon = self.weapon(slot);
        (weapon.state, weapon.state_total_ms)
    }

    fn empty_magazine(&self, slot: usize) {
        let mut weapon = self.weapon(slot);
        weapon.magazine = 0;
        self.ctx
            .registry
            .borrow_mut()
            .set_component(self.weapons[slot], weapon)
            .unwrap();
    }

    fn snapshot(&self) -> Snapshot {
        let inventory = self.inventory();
        Snapshot {
            active_slot: inventory.active_slot,
            switch: (inventory.switch_target, inventory.switch_raise_ms),
            weapons: (0..self.weapons.len())
                .map(|slot| {
                    let (state, timers, sub_ms) = weapon_timers(&self.ctx, self.weapons[slot]);
                    (state, timers, sub_ms, self.weapon(slot).magazine)
                })
                .collect(),
        }
    }

    /// Ticks until `done`, one of which `press` begins.
    fn ticks_until(&mut self, press: Press, done: impl Fn(&Self) -> bool) -> u32 {
        self.tick(press);
        for ticks in 1..2000 {
            if done(self) {
                return ticks;
            }
            self.tick(Press {
                select: None,
                ..press
            });
        }
        panic!("the action never ends");
    }

    /// Finish the raise into `slot`, returning the ticks it still took.
    fn finish_raise(&mut self, slot: usize) -> u32 {
        assert_eq!(self.state(slot).0, WieldableState::Raising);
        self.ticks_until(IDLE, |host| host.state(slot).0 == WieldableState::Idle)
    }

    /// Switch to `slot` and wait for it: the ticks its lower and raise took.
    fn switch(&mut self, slot: usize) -> [u32; 2] {
        let lower = self.ticks_until(select(slot), |host| host.inventory().active_slot == slot);
        [lower, self.finish_raise(slot)]
    }

    /// Reload `slot`, in hand, from empty: the ticks until its first rounds.
    fn reload(&mut self, slot: usize) -> u32 {
        self.empty_magazine(slot);
        let ticks = self.ticks_until(RELOAD, |host| host.weapon(slot).magazine > 0);
        self.tick(IDLE);
        ticks
    }

    /// A second player, in seat 1, takes over the local command.
    fn hand_over_to_next_player(&mut self) {
        let next = spawn_player(&self.ctx);
        let mut registry = self.ctx.registry.borrow_mut();
        registry.bind_pawn_seat(next, Seat(1));
        registry.mark_local_player_pawn(next).unwrap();
        self.pawn = next;
    }

    fn assert_latched(&self, target: usize, raise_ms: u32) {
        let inventory = self.inventory();
        assert_eq!(inventory.switch_target, Some(target));
        assert_eq!(inventory.switch_raise_ms, Some(raise_ms));
    }
}

/// Names the signature the runner's closure is inferred from.
fn ai_stage<R, F>(run: F) -> F
where
    F: FnMut(&mut EntityRegistry, f32, AiStep<'_>, &mut SimAiHost<'_>) -> R,
{
    run
}

fn write_skill(ctx: &ScriptCtx, name: &str, seat: Seat, value: f32) {
    ctx.slot_table
        .borrow_mut()
        .get_mut(name)
        .unwrap()
        .set_per_seat_value(seat, SlotValue::Number(value));
}

#[test]
fn player_speeds_follow_their_store_slots() {
    let mut veteran = super::npc_timing_tests::guard(speeds(Some(lit(1.25)), None));
    veteran.canonical_name = Some("veteran".to_string());
    let mut host = Host::with(
        skilled(),
        &[
            weapon("rifle", [300, 400, 1200], "magazine"),
            weapon("shotgun", [180, 260, 500], "magazine"),
        ],
        vec![veteran],
    );
    let veteran = spawn_npc(&host.ctx, "veteran");
    host.idle(1);
    assert_eq!(host.switch(1), [passes(300), passes(260)], "no skill yet");
    assert_eq!(host.reload(1), passes(500));

    // One stat each: neither moves the other's action.
    host.set_skill(HANDS, Seat(0), 1.0);
    assert_eq!(host.switch(0), [passes(90), passes(200)]);
    assert_eq!(host.reload(0), passes(1200));
    host.set_skill(LOADER, Seat(0), 0.5);
    assert_eq!(host.reload(0), passes(800));
    assert_eq!(host.switch(1), [passes(150), passes(130)]);
    assert_eq!(host.reload(1), passes(333));
    // Another seat's stat is another player's.
    host.set_skill(HANDS, Seat(1), 9.0);
    host.set_skill(HANDS, Seat(0), -0.5);
    assert_eq!(host.switch(0), [passes(360), passes(800)]);

    // The veteran's 300 ms and 260 ms at 1.25, on no evaluation of its own.
    host.ctx
        .registry
        .borrow_mut()
        .queue_npc_equipment_request(NpcEquipmentRequest {
            subjects: vec![veteran],
            kind: NpcEquipmentRequestKind::Wield {
                weapon: "shotgun".to_string(),
            },
        });
    let mut ticks = [0; 2];
    let evaluated = evaluations(|| {
        ticks = super::npc_timing_tests::npc_switch(&mut host, veteran, "shotgun");
    });
    assert_eq!(ticks, [passes(240), passes(208)]);
    let run = (ticks[0] + ticks[1]) as usize;
    assert_eq!(evaluated, run * 2, "the player's two entries, each tick");
}

#[test]
fn stat_write_applies_from_the_next_evaluation() {
    let weapons = [
        weapon("rifle", [200, 200, 400], "magazine"),
        weapon("shotgun", [200, 200, 400], "magazine"),
    ];
    for reload in [false, true] {
        let begun = |host: &Host| host.state(0).1;
        let press = if reload { RELOAD } else { select(1) };
        let (stat, [plain, quick]) = if reload {
            (LOADER, [400, 200])
        } else {
            (HANDS, [200, 100])
        };
        // Before the tick's evaluation.
        let mut host = Host::new(skilled(), &weapons);
        host.empty_magazine(0);
        host.idle(1);
        host.set_skill(stat, Seat(0), 1.0);
        host.tick(press);
        assert_eq!(begun(&host), quick, "reload: {reload}");

        // After it, ahead of the same tick's commands.
        let mut host = Host::new(skilled(), &weapons);
        host.empty_magazine(0);
        host.idle(1);
        let ctx = host.ctx.clone();
        host.tick_with(press, |_| write_skill(&ctx, stat, Seat(0), 1.0), |_| {});
        assert_eq!(begun(&host), plain, "reload: {reload}");
        // The action it missed runs on, and the next one takes it.
        host.idle(60);
        if reload {
            assert_eq!(host.weapon(0).magazine, 6);
            assert_eq!(host.reload(0), passes(quick));
        } else {
            assert_eq!(host.switch(0), [passes(quick); 2]);
        }
    }
}

#[test]
fn speed_change_moves_no_running_action() {
    let weapons = [
        weapon("rifle", [200, 300, 400], "magazine"),
        weapon("shotgun", [500, 240, 100], "perShell"),
    ];
    for changed in [-0.5, 3.0] {
        // Mid-lower: that lower and the raise after it, then mid-raise.
        for change_at in [2, passes(200) + 2] {
            let mut host = Host::new(skilled(), &weapons);
            let mut ends = Vec::new();
            for tick in 1..=passes(200) + passes(240) {
                if tick == change_at {
                    host.set_skill(HANDS, Seat(0), changed);
                }
                host.tick(if tick == 1 { select(1) } else { IDLE });
                let raised = host.state(1).0 == WieldableState::Idle;
                ends.push((host.inventory().active_slot, raised));
            }
            let lowered = ends.iter().position(|(slot, _)| *slot == 1).unwrap();
            assert_eq!(lowered as u32 + 1, passes(200), "{changed} at {change_at}");
            assert_eq!(host.state(1), (WieldableState::Idle, 0));
            assert!(!ends[ends.len() - 2].1, "the raise ran to its latched end");
        }

        // Mid-reload.
        let mut host = Host::new(skilled(), &weapons);
        host.empty_magazine(0);
        host.tick(RELOAD);
        host.set_skill(LOADER, Seat(0), changed);
        host.idle(passes(400) - 2);
        assert_eq!(host.weapon(0).magazine, 0, "{changed}");
        host.idle(1);
        assert_eq!(host.weapon(0).magazine, 6, "{changed}");

        // Mid-shell: this shell keeps its end and the next takes the new speed.
        let mut host = Host::new(skilled(), &weapons);
        host.switch(1);
        host.empty_magazine(1);
        host.tick(RELOAD);
        assert_eq!(host.state(1), (WieldableState::ShellLoading, 100));
        host.set_skill(LOADER, Seat(0), changed);
        host.idle(passes(100) - 2);
        assert_eq!(host.weapon(1).magazine, 0, "{changed}");
        assert_eq!(host.state(1), (WieldableState::ShellLoading, 100));
        host.idle(1);
        assert_eq!(host.weapon(1).magazine, 1, "{changed}");
        let next = if changed > 0.0 { 25 } else { 200 };
        assert_eq!(host.state(1), (WieldableState::ShellLoading, next));
    }
}

#[test]
fn shells_shorter_than_a_tick_all_load_at_the_composed_time() {
    // 20 ms shells at speed 4 are 5 ms: three fit in the first tick, and the
    // time left over from each tick reaches the next one's shells.
    let mut host = Host::new(skilled(), &[weapon("shotgun", [0, 0, 20], "perShell")]);
    host.set_skill(LOADER, Seat(0), 3.0);
    host.empty_magazine(0);
    host.tick(RELOAD);
    assert_eq!(host.weapon(0).magazine, 3);
    assert_eq!(host.state(0), (WieldableState::ShellLoading, 5));
    host.tick(IDLE);
    assert_eq!(host.weapon(0).magazine, 6);
    assert_eq!(host.state(0), (WieldableState::Idle, 0));
}

#[test]
fn a_retarget_keeps_the_lower_and_raises_at_the_speed_it_was_pressed_at() {
    let mut host = Host::new(
        skilled(),
        &[
            weapon("rifle", [200, 0, 400], "magazine"),
            weapon("shotgun", [900, 80, 400], "magazine"),
            weapon("pistol", [900, 400, 400], "magazine"),
        ],
    );
    host.set_skill(HANDS, Seat(0), 1.0);
    host.tick(select(1));
    host.assert_latched(1, 40);
    host.idle(1);
    host.set_skill(HANDS, Seat(0), 3.0);
    host.tick(select(2));
    host.assert_latched(2, 100);
    assert_eq!(host.state(0), (WieldableState::Lowering, 100));
    host.idle(passes(100) - 4);
    assert_eq!(host.inventory().active_slot, 0);
    host.idle(1);
    assert_eq!(host.inventory().active_slot, 2);
    assert_eq!(host.state(2), (WieldableState::Raising, 100));
    assert_eq!(host.finish_raise(2), passes(100));
}

#[test]
fn reselecting_at_a_new_speed_changes_no_latch() {
    let mut host = Host::new(
        skilled(),
        &[
            weapon("rifle", [200, 900, 400], "magazine"),
            weapon("shotgun", [900, 80, 400], "magazine"),
        ],
    );
    host.set_skill(HANDS, Seat(0), 1.0);
    host.tick(select(1));
    for (slot, skill) in [(1, 3.0), (0, 7.0), (1, -0.5)] {
        host.set_skill(HANDS, Seat(0), skill);
        host.tick(select(slot));
        host.assert_latched(1, 40);
        assert_eq!(host.state(0), (WieldableState::Lowering, 100));
    }
    host.idle(passes(100) - 4);
    assert_eq!(host.state(1), (WieldableState::Raising, 40));
    host.tick(select(1));
    assert_eq!(host.state(1), (WieldableState::Raising, 40));
}

#[test]
fn a_press_mid_raise_lowers_at_the_speed_of_that_press() {
    let mut host = Host::new(
        skilled(),
        &[
            weapon("rifle", [0, 0, 400], "magazine"),
            weapon("shotgun", [200, 1000, 400], "magazine"),
            weapon("pistol", [900, 600, 400], "magazine"),
        ],
    );
    host.set_skill(HANDS, Seat(0), 1.0);
    host.tick(select(1));
    host.idle(3);
    assert_eq!(host.state(1), (WieldableState::Raising, 500));
    host.set_skill(HANDS, Seat(0), 3.0);
    host.tick(select(2));
    host.assert_latched(2, 150);
    assert_eq!(host.state(1), (WieldableState::Lowering, 50));
    host.idle(passes(50) - 1);
    assert_eq!(host.state(2), (WieldableState::Raising, 150));
}

#[test]
fn a_dropped_or_refused_switch_leaves_no_composed_raise() {
    type Ending = (&'static str, fn(&Host));
    let endings: [Ending; 3] = [
        ("refused at its begin", |host| {
            assert!(super::super::weapon_stage::refuse_local_switch(
                &mut host.ctx.registry.borrow_mut(),
                host.pawn,
                1,
                0
            ));
        }),
        ("target dropped", |host| {
            release_wieldable(&mut host.ctx.registry.borrow_mut(), host.pawn, 1).unwrap();
        }),
        ("weapon in hand dropped", |host| {
            release_wieldable(&mut host.ctx.registry.borrow_mut(), host.pawn, 0).unwrap();
        }),
    ];
    for (ending, end) in endings {
        let mut host = Host::new(
            skilled(),
            &[
                weapon("rifle", [200, 0, 400], "magazine"),
                weapon("shotgun", [0, 1000, 400], "magazine"),
                weapon("pistol", [0, 200, 400], "magazine"),
            ],
        );
        host.set_skill(HANDS, Seat(0), 1.0);
        host.tick(select(1));
        host.assert_latched(1, 500);
        end(&host);
        let inventory = host.inventory();
        assert_eq!(inventory.switch_target, None, "{ending}");
        assert_eq!(inventory.switch_raise_ms, None, "{ending}");
        for slot in 0..3 {
            assert_eq!(host.state(slot), (WieldableState::Idle, 0), "{ending}");
        }
        host.set_skill(HANDS, Seat(0), 3.0);
        host.ticks_until(select(2), |host| host.inventory().active_slot == 2);
        assert_eq!(host.state(2), (WieldableState::Raising, 50), "{ending}");
    }
}

#[test]
fn fire_is_admitted_on_the_tick_a_shortened_raise_ends() {
    let weapons = [
        weapon("rifle", [0, 0, 400], "magazine"),
        weapon("shotgun", [0, 1000, 400], "magazine"),
    ];
    let ticks_to_fire = |host: &mut Host| {
        assert_eq!(host.state(1), (WieldableState::Raising, 400));
        let loaded = host.weapon(1).magazine;
        host.ticks_until(FIRE, |host| host.weapon(1).magazine < loaded)
    };
    // 1000 ms at speed 2.5.
    let quicken = |host: &Host, seat| host.set_skill(HANDS, seat, 1.5);

    let mut host = Host::new(skilled(), &weapons);
    quicken(&host, Seat(0));
    host.tick(select(1));
    assert_eq!(ticks_to_fire(&mut host), passes(400));

    // An earlier raise at half speed, cut short by a switch.
    let mut host = Host::new(skilled(), &weapons);
    host.set_skill(HANDS, Seat(0), -0.5);
    host.tick(select(1));
    host.idle(3);
    assert_eq!(host.state(1), (WieldableState::Raising, 2000));
    host.tick(select(0));
    quicken(&host, Seat(0));
    host.tick(select(1));
    assert_eq!(ticks_to_fire(&mut host), passes(400));

    // Cut short by a drop, for the same wielder and for the next one.
    for next_wielder in [false, true] {
        let mut host = Host::new(skilled(), &weapons);
        host.set_skill(HANDS, Seat(0), -0.5);
        host.tick(select(1));
        host.idle(3);
        let dropped = release_wieldable(&mut host.ctx.registry.borrow_mut(), host.pawn, 1).unwrap();
        let seat = if next_wielder {
            host.hand_over_to_next_player();
            release_wieldable(&mut host.ctx.registry.borrow_mut(), host.pawn, 1).unwrap();
            Seat(1)
        } else {
            Seat(0)
        };
        assert!(acquire_wieldable_at(
            &mut host.ctx.registry.borrow_mut(),
            host.pawn,
            1,
            dropped
        ));
        quicken(&host, seat);
        host.tick(select(0));
        host.tick(select(1));
        assert_eq!(
            ticks_to_fire(&mut host),
            passes(400),
            "next wielder: {next_wielder}"
        );
    }
}

#[test]
fn own_shot_recovery_outlasts_a_shortened_raise() {
    let mut host = Host::new(
        skilled(),
        &[
            timed_weapon("rifle", [0, 400, 400], "magazine", 1000.0),
            weapon("shotgun", [0, 0, 400], "magazine"),
        ],
    );
    host.set_skill(HANDS, Seat(0), 3.0);
    host.tick(FIRE);
    let fired = host.weapon(0).magazine;
    assert_eq!(fired, 5);
    host.tick(select(1));
    host.tick(select(0));
    assert_eq!(host.state(0), (WieldableState::Raising, 100));
    let owed = host.weapon(0).cooldown_remaining_ms;
    assert!(owed > 900.0, "a holstered weapon keeps what it owes");
    let waited = host.ticks_until(FIRE, |host| host.weapon(0).magazine < fired);
    let step_ms = DT * 1000.0;
    assert!(
        (waited as f32 * step_ms - owed).abs() <= step_ms,
        "fired {waited} ticks into the {owed} ms it owed"
    );
}

#[test]
fn speeds_at_one_change_no_tick() {
    let weapons = [
        weapon("rifle", [130, 333, 1000], "magazine"),
        weapon("shotgun", [75, 1, 90], "perShell"),
        weapon("pistol", [0, 0, 1], "magazine"),
    ];
    // Lowers, re-targets, a cut-short raise, both reload styles and fire.
    let script = |tick: u32| match tick {
        0 => RELOAD,
        70 => select(1),
        73 => select(2),
        90 | 130 => select(1),
        95 => select(0),
        101 => select(2),
        140 => RELOAD,
        180 => FIRE,
        200 => select(0),
        _ => IDLE,
    };
    let trace = |weapon_speed| {
        let mut host = Host::new(weapon_speed, &weapons);
        (0..3).for_each(|slot| host.empty_magazine(slot));
        (0..260)
            .map(|tick| {
                host.tick(script(tick));
                host.snapshot()
            })
            .collect::<Vec<_>>()
    };
    let omitted = trace(None);
    // The authored durations, on the ticks they have always taken.
    let first =
        |done: &dyn Fn(&Snapshot) -> bool| omitted.iter().position(done).unwrap() as u32 + 1;
    assert_eq!(first(&|at| at.weapons[0].3 == 6), passes(1000));
    assert_eq!(first(&|at| at.active_slot == 2), 70 + passes(130));
    assert_eq!(omitted.last().unwrap().active_slot, 0);

    for (authored, weapon_speed) in [
        ("an empty block", speeds(None, None)),
        ("literal 1", speeds(Some(lit(1.0)), Some(lit(1.0)))),
        ("a stat at speed 1", skilled()),
    ] {
        for (tick, (at_one, today)) in trace(weapon_speed).iter().zip(&omitted).enumerate() {
            assert_eq!(at_one, today, "{authored}, tick {tick}");
        }
    }
}

#[test]
fn picked_up_weapon_uses_the_new_wielders_speed() {
    let mut host = Host::new(
        skilled(),
        &[
            weapon("rifle", [200, 200, 400], "magazine"),
            weapon("shotgun", [120, 600, 1200], "magazine"),
        ],
    );
    host.set_skill(HANDS, Seat(0), 1.0);
    host.set_skill(LOADER, Seat(0), 1.0);
    host.set_skill(HANDS, Seat(1), 3.0);
    host.set_skill(LOADER, Seat(1), 2.0);
    assert_eq!(host.switch(1), [passes(100), passes(300)]);
    assert_eq!(host.reload(1), passes(600));

    let dropped = release_wieldable(&mut host.ctx.registry.borrow_mut(), host.pawn, 1).unwrap();
    host.hand_over_to_next_player();
    {
        let mut registry = host.ctx.registry.borrow_mut();
        release_wieldable(&mut registry, host.pawn, 1).unwrap();
        assert!(acquire_wieldable_at(&mut registry, host.pawn, 1, dropped));
        assert!(
            registry
                .get_component::<AmmoReserve>(host.pawn)
                .unwrap()
                .available("rounds")
                > 0
        );
    }
    assert_eq!(host.switch(1), [passes(50), passes(150)]);
    assert_eq!(host.reload(1), passes(400));
    // And it lowers at that speed too, for a weapon of the wielder's own.
    let lower = host.ticks_until(select(0), |host| host.inventory().active_slot == 0);
    assert_eq!(lower, passes(30));
}

#[test]
fn an_action_in_flight_across_a_hot_reload_keeps_its_end_tick() {
    let weapons = [
        weapon("rifle", [200, 200, 400], "magazine"),
        weapon("shotgun", [200, 200, 400], "magazine"),
    ];
    let edit = |host: &Host| {
        let mut edited = player(speeds(Some(lit(4.0)), Some(lit(2.0))));
        edited.inventory = Some(InventoryDescriptor {
            quick_melee: Default::default(),
            loadout: vec!["rifle".to_string(), "shotgun".to_string()],
            slots: None,
            when_full: Default::default(),
        });
        hot_reload(&host.ctx, edited);
    };
    let mut host = Host::new(skilled(), &weapons);
    host.tick(select(1));
    host.idle(2);
    edit(&host);
    host.idle(passes(200) - 4);
    assert_eq!(host.inventory().active_slot, 0);
    host.idle(1);
    assert_eq!(host.state(1), (WieldableState::Raising, 200));
    assert_eq!(host.finish_raise(1), passes(200));
    assert_eq!(host.switch(0), [passes(50); 2]);

    let mut host = Host::new(skilled(), &weapons);
    host.ticks_until(select(1), |host| host.inventory().active_slot == 1);
    host.idle(2);
    edit(&host);
    assert_eq!(host.finish_raise(1), passes(200) - 2);

    let mut host = Host::new(skilled(), &weapons);
    host.empty_magazine(0);
    host.tick(RELOAD);
    host.idle(2);
    edit(&host);
    host.idle(passes(400) - 4);
    assert_eq!(host.weapon(0).magazine, 0);
    host.idle(1);
    assert_eq!(host.weapon(0).magazine, 6);
    assert_eq!(host.reload(0), passes(200));
}
