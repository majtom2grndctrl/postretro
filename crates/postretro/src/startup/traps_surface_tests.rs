// Projectile traps as compiled content/dev levels (`trap-volley`, `trap-wave` twins), host-ticked.
// See: context/lib/entity_model.md §Components (ProjectileTrap) · context/lib/scripting.md §12

use glam::Vec3;
use postretro_entities::components::projectile_trap::TrapRequest;
use postretro_entities::{EntityId, Transform};

use super::level_host::{Level, SETTLE};
use super::teleporters_surface_tests::compile;

const VOLLEY_WEAPON: &str = "enemy_rifle";

fn ms_ticks(ms: f32) -> u32 {
    (f64::from(ms) * 1000.0 / 16_667.0).ceil().max(1.0) as u32
}

// First slice: a `start_on_spawn` trap in a level with no script fires on its
// own from install, every shot credits no attacker, and every shot surfaces a
// presentation mirror classed by its weapon plus an `activate` cue on the trap.
#[test]
fn volley_sentry_starts_on_spawn_with_attackerless_mirrored_shots() {
    let out = tempfile::tempdir().unwrap();
    let mut level = Level::install(compile("trap-volley", out.path()));
    assert!(level.wire.is_none(), "trap-volley carries no data script");
    let sentry = level.trap("sentry");
    assert!(
        level.component(sentry).is_armed(),
        "enemy_rifle arms the trap"
    );
    let interval = ms_ticks(2000.0);
    let phase = ms_ticks(500.0);
    level.run((phase + 2 * interval + 1) as usize);
    assert_eq!(
        level.shot_ticks(sentry),
        vec![phase, phase + interval, phase + 2 * interval],
        "its first execution lands `phase` after the first authoritative tick"
    );
    for shot in level.shots.iter().filter(|shot| shot.trap == sentry) {
        assert_eq!(shot.class, VOLLEY_WEAPON);
        let projectile = &shot.launched;
        assert!(projectile.attackerless);
        assert_eq!(projectile.credit_source, "enemy.rifle");
        assert!(
            level
                .fire_cues
                .iter()
                .any(|(tick, trap, id)| *tick == shot.tick
                    && *trap == sentry
                    && *id == projectile.source_shot),
            "an activate cue carries the shot's id"
        );
    }
    assert_eq!(level.own_shots, 0, "a trap's shot is not the player's");
    for tag in ["volley", "updown"] {
        for trap in level.traps(tag) {
            assert!(
                level.shot_ticks(trap).is_empty(),
                "`{tag}` waits for its plate"
            );
        }
    }
}

// A connected client installs the same armed traps but starts none:
// `start_on_spawn` is a host request, and the host's shots reach the client
// as mirrored projectiles.
#[test]
fn client_install_arms_traps_without_starting_them() {
    let out = tempfile::tempdir().unwrap();
    let level = Level::install_as(compile("trap-volley", out.path()), true);
    let sentry = level.component(level.trap("sentry"));
    assert!(sentry.is_armed(), "the client resolves the same weapon");
    assert_eq!(sentry.pending, Default::default(), "nothing latched");
    assert!(
        sentry.runtime.unwrap().schedule.is_none(),
        "no schedule on the client"
    );
    let host = Level::install(compile("trap-volley", out.path()));
    assert!(
        host.component(host.trap("sentry")).pending.start.is_some(),
        "the host latches the sentry's start"
    );
}

// Every map spelling of the facing: `angle`, `angles`, `mangle`, and the
// legacy up (-1) and down (-2) sentinels.
#[test]
fn volley_traps_fire_along_their_authored_facing() {
    let out = tempfile::tempdir().unwrap();
    let mut level = Level::install(compile("trap-volley", out.path()));
    let volley = level.traps("volley");
    assert_eq!(volley.len(), 4);
    let updown = level.traps("updown");
    assert_eq!(updown.len(), 2);
    for &trap in volley.iter().chain(&updown) {
        postretro_sim::traps::issue_trap_request(
            &mut level.ctx.registry.borrow_mut(),
            trap,
            TrapRequest::Fire,
        );
    }
    let shots = level.frame();
    assert_eq!(shots.len(), 6);
    for shot in shots {
        let projectile = &shot.launched;
        let origin = level
            .ctx
            .registry
            .borrow()
            .get_component::<Transform>(shot.trap)
            .unwrap()
            .position;
        let launched = level
            .ctx
            .registry
            .borrow()
            .get_component::<Transform>(shot.projectile)
            .unwrap()
            .position;
        assert!(
            launched.abs_diff_eq(origin, 1e-5),
            "it fires from its origin"
        );
        // Quake yaw 180 faces engine +Z; -1 is up (+Y), -2 down (-Y).
        let expected = if volley.contains(&shot.trap) {
            Vec3::Z
        } else if origin.y < 1.0 {
            Vec3::Y
        } else {
            Vec3::NEG_Y
        };
        assert!(
            Vec3::from(projectile.direction).abs_diff_eq(expected, 1e-5),
            "trap {:?} fires along {:?}, expected {expected}",
            shot.trap,
            projectile.direction
        );
        assert_eq!(projectile.speed, 20.0, "enemy_rifle's speed");
        assert_eq!(projectile.damage, 10.0, "enemy_rifle's damage");
    }
}

// The no-script fixture, with a player entering each plate, fires every
// tagged trap on the Enter tick.
#[test]
fn volley_plates_fire_their_tagged_traps_on_the_enter_tick() {
    let out = tempfile::tempdir().unwrap();
    let mut level = Level::install(compile("trap-volley", out.path()));
    level.run(SETTLE);
    let height = level.position().y;
    for (plate, tag) in [("volley_plate", "volley"), ("updown_plate", "updown")] {
        let (trigger, min, max) = level.trigger(plate);
        level.place((min + max) * 0.5, height);
        let traps = level.traps(tag);
        let mut enter_tick = None;
        for _ in 0..SETTLE {
            let shots = level.frame();
            if level.entered(trigger) {
                let fired: Vec<EntityId> = shots
                    .iter()
                    .filter(|shot| traps.contains(&shot.trap))
                    .map(|shot| shot.trap)
                    .collect();
                assert_eq!(
                    fired.len(),
                    traps.len(),
                    "every `{tag}` trap fires on the Enter tick"
                );
                enter_tick = Some(level.tick - 1);
                break;
            }
        }
        let enter_tick = enter_tick.expect("the pawn entered the plate");
        for &trap in &traps {
            assert_eq!(level.shot_ticks(trap), vec![enter_tick]);
        }
    }
}

const STEP_MS: f32 = 250.0;
const GAP_MS: f32 = 1500.0;
const PASSES: usize = 3;

impl Level {
    /// The `wave` traps in the scripts' sweep order: ascending engine x.
    fn wave(&self) -> Vec<EntityId> {
        let mut traps = self.traps("wave");
        let registry = self.ctx.registry.borrow();
        traps.sort_by(|a, b| {
            let x = |id: &EntityId| registry.get_component::<Transform>(*id).unwrap().position.x;
            x(a).total_cmp(&x(b))
        });
        traps
    }

    /// Settle, then step onto `plate` and run frames until its Enter fires.
    /// Returns the Enter tick.
    fn enter(&mut self, plate: &str) -> u32 {
        self.run(SETTLE);
        let height = self.position().y;
        let (trigger, min, max) = self.trigger(plate);
        self.place((min + max) * 0.5, height);
        for _ in 0..SETTLE {
            self.frame();
            if self.entered(trigger) {
                return self.tick - 1;
            }
        }
        panic!("the pawn never entered `{plate}`");
    }
}

/// The sweep's shot ticks per trap under the timing rule: the first step
/// acts on the Enter tick; every later step one tick after its summed waits.
fn expected_sweep(enter: u32, traps: usize) -> Vec<Vec<u32>> {
    let (step, gap) = (ms_ticks(STEP_MS), ms_ticks(GAP_MS));
    let mut per_trap = vec![Vec::new(); traps];
    let mut waited = 0;
    for pass in 0..PASSES {
        for (index, ticks) in per_trap.iter_mut().enumerate() {
            if pass > 0 && index == 0 {
                waited += gap;
            } else if index > 0 {
                waited += step;
            }
            ticks.push(if waited == 0 {
                enter
            } else {
                enter + waited + 1
            });
        }
    }
    per_trap
}

fn sweep_shots(map: &'static str) -> (Vec<Vec<u32>>, u32, String) {
    let out = tempfile::tempdir().unwrap();
    let mut level = Level::install(compile(map, out.path()));
    let wave = level.wave();
    assert_eq!(wave.len(), 5, "five `wave` traps");
    let enter = level.enter("sweep_plate");
    level.run(600);
    let shots = wave.iter().map(|&trap| level.shot_ticks(trap)).collect();
    (
        shots,
        enter,
        level.wire.clone().expect("the wave level has a script"),
    )
}

// The `trap-wave` twins fire their traps in sweep order on the shot ticks
// their constants imply, and the two runtimes record the same ticks and wire.
#[test]
fn wave_sweep_fires_in_order_on_its_constant_ticks_in_both_runtimes() {
    let (ts, ts_enter, ts_wire) = sweep_shots("trap-wave");
    let (luau, luau_enter, luau_wire) = sweep_shots("trap-wave-luau");
    assert_eq!(ts_wire, luau_wire, "TS and Luau setupLevel wire diverged");
    assert_eq!(ts, expected_sweep(ts_enter, 5), "TypeScript sweep ticks");
    assert_eq!(
        luau.iter()
            .map(|ticks| ticks
                .iter()
                .map(|tick| tick - luau_enter)
                .collect::<Vec<_>>())
            .collect::<Vec<_>>(),
        ts.iter()
            .map(|ticks| ticks.iter().map(|tick| tick - ts_enter).collect::<Vec<_>>())
            .collect::<Vec<_>>(),
        "the runtimes record the same shot ticks"
    );
}

fn loop_shots(map: &'static str) {
    let out = tempfile::tempdir().unwrap();
    let mut level = Level::install(compile(map, out.path()));
    let wave = level.wave();
    let enter = level.enter("loop_zone");
    let period = ms_ticks(wave.len() as f32 * STEP_MS + GAP_MS);
    let phase = |index: usize| {
        if index == 0 {
            0
        } else {
            ms_ticks(index as f32 * STEP_MS)
        }
    };
    // Leave on the tick trap 0's third repeat is due.
    let exit = enter + 2 * period;
    level.run((exit - level.tick) as usize);
    level.place(Vec3::new(1000.0, level.position().y, 1000.0), 0.0);
    level.run(2 * period as usize);
    for (index, &trap) in wave.iter().enumerate() {
        let expected: Vec<u32> = (0..3)
            .map(|repeat| enter + phase(index) + repeat * period)
            .filter(|&tick| tick < exit)
            .collect();
        assert_eq!(level.shot_ticks(trap), expected, "{map}: wave trap {index}");
    }
    for &trap in &wave {
        let component = level.component(trap);
        assert!(
            component.runtime.unwrap().schedule.is_none(),
            "leaving the zone stopped every trap"
        );
    }
}

// Entering `loop_zone` fires trap i at its rounded phase, then once
// per rounded period; leaving on a due tick fires nothing on that tick or after.
#[test]
fn wave_loop_zone_staggers_repeats_and_stops_on_exit_in_both_runtimes() {
    loop_shots("trap-wave");
    loop_shots("trap-wave-luau");
}

// A level reinstall drops every trap request, schedule and parked step
// from the old install.
#[test]
fn reinstall_drops_old_trap_work() {
    let out = tempfile::tempdir().unwrap();
    let mut level = Level::install(compile("trap-wave", out.path()));
    let wave = level.wave();
    level.enter("sweep_plate");
    assert_eq!(level.shots.len(), 1, "the sweep's first step fired");
    // A latched request and a started schedule, both still owed.
    for &trap in &wave {
        postretro_sim::traps::issue_trap_request(
            &mut level.ctx.registry.borrow_mut(),
            trap,
            TrapRequest::Start {
                interval_ms: Some(100.0),
                phase_ms: Some(400.0),
            },
        );
    }
    level.reinstall(compile("trap-wave", out.path()));
    let before = level.shots.len();
    level.run(600);
    assert_eq!(
        level.shots.len(),
        before,
        "no old trap work fires in the new install"
    );
}

// A mod hot reload keeps a schedule already running, on its pre-reload
// anchor, and a latched request, with their install-time weapon; it drops the
// sweep's parked tail. The replaced descriptor reaches traps at the next
// install.
#[test]
fn mod_hot_reload_keeps_started_traps_and_latched_requests() {
    let out = tempfile::tempdir().unwrap();
    let mut level = Level::install(compile("trap-wave", out.path()));
    let wave = level.wave();
    level.enter("sweep_plate");
    // Start the last trap and let its schedule run partway into an interval.
    let started = wave[4];
    postretro_sim::traps::issue_trap_request(
        &mut level.ctx.registry.borrow_mut(),
        started,
        TrapRequest::Start {
            interval_ms: Some(1000.0),
            phase_ms: Some(0.0),
        },
    );
    let anchor = level.tick;
    level.run(5);
    // Latch a fire on the second trap, as a frame-end drain would.
    postretro_sim::traps::issue_trap_request(
        &mut level.ctx.registry.borrow_mut(),
        wave[1],
        TrapRequest::Fire,
    );
    // The mod reloads with a replaced weapon descriptor.
    {
        let mut data = level.ctx.data_registry.borrow_mut();
        let mut entities = data.entities.clone();
        for descriptor in &mut entities {
            if descriptor.canonical_name.as_deref() == Some(VOLLEY_WEAPON) {
                descriptor.weapon.as_mut().unwrap().damage = 99.0;
            }
        }
        data.replace_entity_types(entities);
    }
    level.app.rebuild_reactions_after_staged_commit();
    let reloaded_at = level.tick;
    level.run(200);
    assert_eq!(
        level.shot_ticks(wave[1]),
        vec![reloaded_at],
        "the latched fire survives and acts on the next tick; the parked sweep does not"
    );
    for &trap in &wave[2..4] {
        assert!(
            level.shot_ticks(trap).is_empty(),
            "the sweep's tail was dropped"
        );
    }
    let interval = ms_ticks(1000.0);
    assert_eq!(
        level.shot_ticks(started)[..4],
        [
            anchor,
            anchor + interval,
            anchor + 2 * interval,
            anchor + 3 * interval
        ],
        "the started trap keeps its schedule across the reload"
    );
    for shot in level.shots.iter().filter(|shot| shot.tick >= reloaded_at) {
        assert_eq!(shot.launched.damage, 10.0, "the install-time weapon fires");
    }
    level.reinstall(compile("trap-wave", out.path()));
    let wave = level.wave();
    postretro_sim::traps::issue_trap_request(
        &mut level.ctx.registry.borrow_mut(),
        wave[0],
        TrapRequest::Fire,
    );
    let shots = level.frame();
    assert_eq!(shots.len(), 1);
    assert_eq!(
        shots[0].launched.damage, 99.0,
        "the next install resolves the replacement"
    );
}
