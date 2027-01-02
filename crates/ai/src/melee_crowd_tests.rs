// Melee crowd row: a whole host tick with 100 NPCs swinging, among 200 bodies
// and among 2,000, through the scheduled fixed tick and the production AI
// cadence. It asserts that the swings happen and land, and prints; no figure is
// a threshold.
// See: context/lib/testing_guide.md §3 (Resource bounds) · context/lib/entity_model.md §7c
//
// Run release, single-threaded, nothing heavy beside it:
//   cargo test --release -p postretro-ai --lib melee_crowd_row -- --ignored --nocapture --test-threads=1
// `POSTRETRO_MELEE_BLOCKS` overrides the sampled blocks for a quick look.
//
// Fifty hostile pairs stand 1.4 m apart in a 40 m patch and swing at each other
// without a pause: the next swing starts before the last window closes, so about
// 100 windows are open on every tick, the worst 100 NPCs can do. Everyone else
// walks a small patrol. The larger crowd keeps the patch as it was and adds
// floor around it, at one body to 8 m² throughout. One player stands in view of
// all of them, so no NPC goes dormant, and every one holds a target that its
// decides look for a route to: the crowd costs its most with nobody swinging.
//
// The same scene runs with nobody swinging, with windows one tick long, and with
// windows of twelve. The three take turns block by block, so a slow spell of the
// machine falls on all of them. Whole ticks are timed with the stage gate off,
// and the stages in ticks of their own. Those also split the sweep in two: the
// lookup's catch-up on the bodies that moved, then the swings themselves.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use postretro_entities::{AiCue, Emitter};
use postretro_sim::ai_host::AiStep;
use postretro_sim::body_line::BodyLine;
use postretro_sim::npc_tiers::ScheduleInput;
use postretro_sim::sim::allegiance::ShotAllegiance;
use postretro_sim::sim::strike_stage::StrikeWorld;
use postretro_sim::weapon::melee::shape::StrikeShape;
use postretro_sim::weapon::melee::sweep::{AimRay, sweep};
use serde_json::json;

use super::scale_support::{FIXED_STEP_MS, Lcg, TierLevel, ms, percentile};
use super::*;
use crate::nav::arena_fixture::tile_grid_section;
use crate::sim::TimingGate;
use crate::sim::cpu_stages::SimStage;

/// Bodies in all, and the blocks sampled: a tick of the larger crowd is long.
const CROWDS: [(usize, usize); 2] = [(200, 6), (2_000, 3)];
const SWINGERS: usize = 100;
const WARM_TICKS: usize = 240;
/// Each block's ticks, by whether the stage gate is on.
const WHOLE_TICKS: usize = 100;
const STAGE_TICKS: usize = 50;

const MARGIN: f32 = 6.0;
const PATCH: f32 = 40.0;
/// One body to 8 m².
const SPACING: f32 = 2.828_427;
/// How long a fighter keeps to one swing before the next, met on its decide.
const SWING_EVERY_MS: f32 = 130.0;
const LONG_WINDOW_MS: u32 = 200;
/// So that no one dies, whatever the run's length.
const HEALTH: f32 = 1.0e6;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Swings {
    None,
    OneTick,
    ManyTicks,
}

impl Swings {
    const ALL: [Self; 3] = [Self::None, Self::OneTick, Self::ManyTicks];

    fn label(self) -> &'static str {
        match self {
            Self::None => "nobody swings",
            Self::OneTick => "1-tick windows",
            Self::ManyTicks => "12-tick windows",
        }
    }
}

/// Two like activities that hand over to each other, since an activity attacks
/// once each time it is entered.
fn fighter_graph(swings: Swings) -> BehaviorGraphDescriptor {
    let action = || (swings != Swings::None).then(|| ActionVerb::attack("chop"));
    let next = |to: &str| {
        vec![edge(
            to,
            IrNode::Ge {
                a: Box::new(brain_input(BRAIN_TIME_IN_ACTIVITY_MS_INPUT)),
                b: Box::new(IrNode::Const {
                    value: IrValue::Number(SWING_EVERY_MS),
                }),
            },
        )]
    };
    let mut graph = engaged_graph(
        "left",
        vec![
            ("left", activity("attack", MotionVerb::Hold, action())),
            ("right", activity("attack_slam", MotionVerb::Hold, action())),
        ],
    );
    graph.envelope.transitions = BTreeMap::from([
        ("left".to_string(), next("right")),
        ("right".to_string(), next("left")),
    ]);
    let end_ms = match swings {
        Swings::ManyTicks => LONG_WINDOW_MS,
        Swings::None | Swings::OneTick => 0,
    };
    let chop: AttackParams = serde_json::from_value(json!({
        "strike": {
            "name": "chop", "arc": 90, "reach": 2, "damage": 5,
            "swingMs": LONG_WINDOW_MS,
            "window": { "startMs": 0, "endMs": end_ms },
        },
        "cooldownMs": 50,
        // No turn: every fighter swings at once.
        "draws": [],
    }))
    .expect("a strike attack");
    graph.attacks = BTreeMap::from([("chop".to_string(), chop)]);
    graph
}

fn walker_graph() -> BehaviorGraphDescriptor {
    let mut graph = engaged_graph(
        "walk",
        vec![("walk", activity("walk", MotionVerb::Patrol, None))],
    );
    graph.patrol = Some(PatrolDescriptor {
        points: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]],
        mode: PatrolMode::Loop,
    });
    graph
}

/// What one tick did, counted outside its timing.
#[derive(Default, Clone, Copy)]
struct Counts {
    open: usize,
    started: usize,
    struck: usize,
    moved: usize,
}

struct Scene {
    swings: Swings,
    registry: Rc<RefCell<EntityRegistry>>,
    world: CollisionWorld,
    nav: NavGraph,
    runtime: AiRuntime,
    tiers: TierLevel,
    factions: FactionRegistry,
    sentiment: RefCell<FactionSentimentState>,
    hit_zones: HitZoneStore,
    movers: MoverTickStateTable,
    touch: TouchSystem,
    progress: ProgressTracker,
    fighters: Vec<EntityId>,
    walkers: Vec<EntityId>,
    places: Vec<Vec3>,
    input_tick: u32,
    whole: Vec<Duration>,
    stages: [Vec<Duration>; STAGES.len()],
    catch_ups: Vec<Duration>,
    sweeps: Vec<Duration>,
    counts: Vec<Counts>,
}

const STAGES: [SimStage; 9] = [
    SimStage::Tick,
    SimStage::Ai,
    SimStage::AiTargeting,
    SimStage::AiPositioning,
    SimStage::AiPerception,
    SimStage::AiGraph,
    SimStage::AiApply,
    SimStage::Steering,
    SimStage::Weapons,
];

/// What one tick cost.
#[derive(Default)]
struct Cost {
    whole: Duration,
    stages: [Duration; STAGES.len()],
    /// The sweep's two parts; zero with the gate off.
    catch_up: Duration,
    swings: Duration,
}

/// Bring the lookup up to date by sweeping a strike that reaches nobody, so the
/// swings after it pay only for themselves.
fn catch_up(reg: &EntityRegistry, world: &StrikeWorld<'_>, from: EntityId) {
    let body = BodyLine::of(reg, from, 1.8).expect("the fighter stands");
    let shape = StrikeShape {
        body,
        yaw: 0.0,
        arc_degrees: 1.0,
        reach: 0.01,
    };
    let aim = AimRay {
        origin: body.eye,
        direction: Vec3::NEG_Z,
    };
    let nobody = ShotAllegiance::unattributed();
    let found = sweep(
        reg,
        world.hit_zones,
        world.collision,
        nobody,
        0.0,
        from,
        shape,
        aim,
        &[],
    );
    assert!(found.is_empty(), "reaches nobody");
}

fn spawn_body(
    reg: &mut EntityRegistry,
    place: Vec3,
    graph: &BehaviorGraphDescriptor,
    state: &str,
) -> EntityId {
    let npc = spawn_enemy(reg, place, authored_brain(graph, state), HEALTH);
    let body = Hitbox {
        half_extents: Vec3::new(0.35, 0.9, 0.35),
        offset: Vec3::ZERO,
    };
    set_enemy_hitbox(reg, npc, body);
    npc
}

/// Steering stops an agent 1.5 radii from its goal, and a patrol takes a point
/// as reached within 0.5 m. At the usual 0.35 m radius every walker would park
/// short of its first point.
const WALKER_RADIUS: f32 = 0.3;

impl Scene {
    /// `crowd` bodies in all, the player among them.
    fn new(crowd: usize, swings: Swings) -> Self {
        let y = chaser_rest_y();
        let outside = crowd - 2 * SWINGERS;
        let patch_cells = (PATCH * PATCH / 8.0) as usize;
        let columns = ((outside + patch_cells) as f32).sqrt().ceil() as usize + 1;
        let side = (columns as f32 * SPACING).max(PATCH);
        let tiles = ((side + 2.0 * MARGIN) / 2.0).ceil() as u32;
        let extent = tiles as f32 * 2.0;

        let mut reg = EntityRegistry::new();
        let player = spawn_player(&mut reg, Vec3::new(2.0, y, 2.0));
        reg.mark_local_player_pawn(player).unwrap();

        let mut fighters = Vec::with_capacity(SWINGERS);
        let graph = fighter_graph(swings);
        for pair in 0..SWINGERS / 2 {
            let middle = Vec3::new(
                MARGIN + ((pair % 8) as f32 + 0.5) * PATCH / 8.0,
                y,
                MARGIN + ((pair / 8) as f32 + 0.5) * PATCH / 7.0,
            );
            let places = [middle - Vec3::X * 0.7, middle + Vec3::X * 0.7];
            let two = places.map(|place| spawn_body(&mut reg, place, &graph, "left"));
            let factions = [CROSSFIRE_RAIDER_FACTION, CROSSFIRE_SENTINEL_FACTION];
            for (own, other) in [(0, 1), (1, 0)] {
                set_crossfire_faction(&mut reg, two[own], factions[own]);
                set_enemy_yaw(&mut reg, two[own], bearing_yaw(places[own], places[other]));
                let mut brain = reg
                    .get_component::<BrainComponent>(two[own])
                    .unwrap()
                    .clone();
                brain.acquired_target = Some(two[other]);
                reg.set_component(two[own], brain).unwrap();
            }
            fighters.extend(two);
        }

        // In the patch, walkers keep to lanes between the rows of fighters,
        // whom nothing but standing still holds in place.
        let mut rng = Lcg(42);
        let walker = walker_graph();
        let mut homes = Vec::with_capacity(crowd - SWINGERS - 1);
        for cell in 0..SWINGERS - 1 {
            homes.push(Vec3::new(
                MARGIN + (cell % 15) as f32 * PATCH / 15.0 + rng.next() * 0.5,
                y,
                MARGIN - 0.8 + (cell / 15) as f32 * PATCH / 7.0 + rng.next() * 0.4,
            ));
        }
        for cell in 0..columns * columns {
            let (x, z) = ((cell % columns) as f32, (cell / columns) as f32);
            if homes.len() == crowd - SWINGERS - 1 {
                break;
            }
            if x * SPACING >= PATCH || z * SPACING >= PATCH {
                homes.push(Vec3::new(
                    MARGIN + x * SPACING + rng.next() * 0.5,
                    y,
                    MARGIN + z * SPACING + rng.next() * 0.5,
                ));
            }
        }
        assert_eq!(homes.len(), crowd - SWINGERS - 1, "room for every walker");
        let walkers: Vec<_> = homes
            .iter()
            .map(|&home| {
                let npc = spawn_body(&mut reg, home, &walker, "walk");
                let agent = AgentComponent::new(WALKER_RADIUS, 1.8, 0.4, TEST_MOVE_SPEED);
                reg.set_component(npc, agent).unwrap();
                npc
            })
            .collect();

        let floor = [(0.0, 0.0), (extent, 0.0), (extent, extent), (0.0, extent)]
            .map(|(x, z)| Vec3::new(x, 0.0, z));
        Self {
            swings,
            registry: Rc::new(RefCell::new(reg)),
            world: CollisionWorld::from_triangles_for_test(
                floor.to_vec(),
                vec![[0, 1, 2], [0, 2, 3]],
            ),
            nav: NavGraph::from_section(&tile_grid_section(tiles, tiles, |_, _| true)),
            runtime: AiRuntime::new(),
            tiers: TierLevel::single_cell(),
            factions: crossfire_sentiments(),
            sentiment: RefCell::new(FactionSentimentState::default()),
            hit_zones: HitZoneStore::new(),
            movers: MoverTickStateTable::default(),
            touch: TouchSystem::default(),
            progress: ProgressTracker::new(),
            fighters,
            walkers,
            places: Vec::new(),
            input_tick: 0,
            whole: Vec::new(),
            stages: Default::default(),
            catch_ups: Vec::new(),
            sweeps: Vec::new(),
            counts: Vec::new(),
        }
    }

    fn bodies(&self) -> usize {
        self.fighters.len() + self.walkers.len() + 1
    }

    fn places(&self) -> Vec<Vec3> {
        let reg = self.registry.borrow();
        self.fighters
            .iter()
            .chain(&self.walkers)
            .map(|&id| reg.get_component::<Transform>(id).unwrap().position)
            .collect()
    }

    /// Fighters whose last window has a tick to come.
    fn mid_window(&self) -> BTreeSet<EntityId> {
        let weapons = &self.runtime.weapons;
        let live = self.fighters.iter().copied();
        live.filter(|&id| weapons.attack_live(id)).collect()
    }

    /// One whole host tick. `staged` times its stages and splits its sweep, which
    /// its whole time then includes.
    fn tick(&mut self, staged: bool) -> (Cost, Counts) {
        let timing = if staged {
            TimingGate::ON
        } else {
            TimingGate::OFF
        };
        let mut cost = Cost::default();
        let mut open = self.mid_window();
        let before = std::mem::take(&mut self.places);
        self.input_tick += 1;
        let released = postretro_sim::weapon::FireButtonState {
            pressed: false,
            active: false,
        };
        let command = SimCommand {
            quick_button: Default::default(),
            attack_mode_selector: Default::default(),
            attack_mode_press: None,
            assist_held: false,
            input_tick: self.input_tick,
            secondary_button: released,
            activation: postretro_foundation::ActivationInput::default(),
            movement: MovementInput {
                wish_dir: Vec2::ZERO,
                jump_pressed: false,
                dash_pressed: false,
                running: false,
                crouch_intent: false,
                facing_yaw: 0.0,
                facing_pitch: 0.0,
                use_pressed: false,
                drop_pressed: false,
                trade_pressed: false,
            },
            fire_button: released,
            reload: false,
            firing_slot: 0,
            select_slot: None,
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        };
        let mut struck = 0;
        let start = Instant::now();
        let events = crate::sim::simulate_tick_scheduled(
            self.registry.clone(),
            &self.world,
            &self.hit_zones,
            Some(&self.nav),
            postretro_collision::EnvironmentView::level_only(STEER_GRAVITY),
            false,
            f64::from(self.input_tick) * f64::from(STEER_DT),
            (0.0, 0.0),
            &mut self.progress,
            |registry, tick_dt, step, host| {
                let split = staged && matches!(step, AiStep::Sweep(_));
                if split && let AiStep::Sweep(world) = &step {
                    let start = Instant::now();
                    catch_up(registry, world, self.fighters[0]);
                    cost.catch_up = start.elapsed();
                }
                let start = Instant::now();
                let result = crate::run_ai_step(registry, &mut self.runtime, tick_dt, step, host);
                if split {
                    cost.swings = start.elapsed();
                }
                result
            },
            Some(ScheduleInput {
                level: &self.tiers.level,
                scheduler: &mut self.tiers.scheduler,
            }),
            &[],
            &mut self.movers,
            &[],
            &command,
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            STEER_DT,
            &mut self.touch,
            &mut Default::default(),
            &[],
            0,
            &self.factions,
            &self.sentiment,
            &Default::default(),
            None,
            &Default::default(),
            None,
            |_, _, _| {},
            |registry| struck += registry.take_impact_dispatches().len(),
            timing,
        );
        cost.whole = start.elapsed();

        let mut started = 0;
        for emission in &events.ai {
            if let (AiCue::Attack { .. }, Emitter::Entity { id, .. }) =
                (&emission.cue, &emission.emitter)
            {
                started += 1;
                open.insert(*id);
            }
        }
        self.places = self.places();
        let moved = before.iter().zip(&self.places).filter(|(a, b)| a != b);
        let counts = Counts {
            open: open.len(),
            started,
            struck,
            moved: moved.count(),
        };
        cost.stages =
            STAGES.map(|stage| Duration::from_nanos(events.cpu.value(stage).unwrap_or_default()));
        (cost, counts)
    }

    fn block(&mut self) {
        for _ in 0..WHOLE_TICKS {
            let (cost, counts) = self.tick(false);
            self.whole.push(cost.whole);
            self.counts.push(counts);
        }
        for _ in 0..STAGE_TICKS {
            let (cost, counts) = self.tick(true);
            for (times, time) in self.stages.iter_mut().zip(cost.stages) {
                times.push(time);
            }
            self.catch_ups.push(cost.catch_up);
            self.sweeps.push(cost.swings);
            self.counts.push(counts);
        }
    }

    fn mean(&self, count: impl Fn(&Counts) -> usize) -> f64 {
        self.counts.iter().map(count).sum::<usize>() as f64 / self.counts.len() as f64
    }

    /// The scene is the one its label says.
    fn check(&self) {
        let label = self.swings.label();
        assert!(
            self.mean(|counts| counts.moved) > 0.8 * self.walkers.len() as f64,
            "{label}: the walkers walk"
        );
        let (open, started) = (
            self.mean(|counts| counts.open),
            self.mean(|counts| counts.started),
        );
        let hurt = {
            let reg = self.registry.borrow();
            let hurt = |id: &&EntityId| player_hp(&reg, **id) < HEALTH;
            self.fighters.iter().filter(hurt).count()
        };
        match self.swings {
            Swings::None => assert_eq!((open, started, hurt), (0.0, 0.0, 0), "{label}"),
            Swings::OneTick => {
                assert_eq!(open, started, "{label}: no window outlives its first tick");
                assert!(started > 5.0, "{label}: {started} swings a tick");
                assert_eq!(hurt, SWINGERS, "{label}: every swing's target is struck");
            }
            Swings::ManyTicks => {
                assert!(open > 0.95 * SWINGERS as f64, "{label}: {open} open");
                assert_eq!(hurt, SWINGERS, "{label}: every swing's target is struck");
            }
        }
    }

    fn print(&mut self) {
        self.whole.sort_unstable();
        let [p50, p99, worst] = [0.5, 0.99, 1.0].map(|p| ms(percentile(&self.whole, p)));
        println!(
            "[Melee] {:>4} bodies | {:<15} | whole tick p50 {p50:>6.2} p99 {p99:>6.2} worst \
             {worst:>6.2} ms ({:>5.1}% of {FIXED_STEP_MS:.2} at p50) | {:>5.1} windows open, \
             {:>4.1} started, {:>4.1} struck, {:>6.1} moved a tick",
            self.bodies(),
            self.swings.label(),
            p50 * 100.0 / FIXED_STEP_MS,
            self.mean(|counts| counts.open),
            self.mean(|counts| counts.started),
            self.mean(|counts| counts.struck),
            self.mean(|counts| counts.moved),
        );
        let named = STAGES.iter().map(|stage| format!("{stage:?}"));
        let split = ["catch-up", "swings"].map(String::from);
        let times = self.stages.iter_mut();
        let stages: Vec<String> = named
            .chain(split)
            .zip(times.chain([&mut self.catch_ups, &mut self.sweeps]))
            .map(|(name, times)| {
                times.sort_unstable();
                let [p50, p99] = [0.5, 0.99].map(|p| ms(percentile(times, p)));
                format!("{name} {p50:.3}/{p99:.3}")
            })
            .collect();
        println!("[Melee]   stages p50/p99 ms: {}", stages.join(" | "));
    }
}

#[test]
#[ignore = "manual measurement; run release, single-threaded, on a quiet machine"]
fn melee_crowd_row() {
    let blocks = std::env::var("POSTRETRO_MELEE_BLOCKS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok());
    for (crowd, usual) in CROWDS {
        let blocks = blocks.unwrap_or(usual);
        println!(
            "[Melee] host tick, {} whole and {} staged ticks a scene after {WARM_TICKS} warm",
            blocks * WHOLE_TICKS,
            blocks * STAGE_TICKS
        );
        let mut scenes = Swings::ALL.map(|swings| Scene::new(crowd, swings));
        for scene in &mut scenes {
            assert_eq!(scene.bodies(), crowd);
            for _ in 0..WARM_TICKS {
                scene.tick(false);
            }
        }
        for _ in 0..blocks {
            scenes.iter_mut().for_each(Scene::block);
        }
        for scene in &mut scenes {
            scene.print();
            scene.check();
        }
    }
}
