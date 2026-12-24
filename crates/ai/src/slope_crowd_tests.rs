// Slope crowd row: what the AI and steering ticks cost for a crowd on a ridge
// between two floors. It proves nothing and only prints.
// See: context/lib/testing_guide.md §Resource bounds
//      context/lib/entity_model.md §7c (Routes and slopes)
//
// Run release, single-threaded, nothing heavy beside it:
//   cargo test --release -p postretro-ai --lib slope_crowd_row -- --ignored --nocapture --test-threads=1
//
// The level: two 80 × 64 m floors with a ridge between them, 24 m wide, on
// 2 × 2 m nav tiles (about 3,000 regions), all of it in view.
// - `climb`: 30 degree sides. The player hops from floor to ridge top to the
//   other floor every 4 s, so the crowd keeps climbing and coming down.
// - `out of reach, …`: 65 degree sides and the player on top. `alike` is a crowd
//   that shares one set of slopes, `mixed` three sets, none of which climb it.
//   A search for it would visit the whole floor, so none may start.
// - `out of reach, cliff`: the same with the sides too steep to be in the mesh,
//   which is how a level too steep for its enemies read before slopes.

use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

use super::scale_support::{
    ArenaDoors, Lcg, Spread, TierLevel, World, ai_stage, ms, orbit, percentile, runtime_for,
    steering_stage,
};
use super::*;
use crate::nav::arena_fixture::tile_grid_section;
use postretro_foundation::SlopeParams;

const TILE: f32 = 2.0;
const FLOOR_X: f32 = 80.0;
const SIDE_X: f32 = 8.0;
const TOP_X: f32 = 8.0;
const LEVEL_X: f32 = 2.0 * (FLOOR_X + SIDE_X) + TOP_X;
const LEVEL_Z: f32 = 64.0;

const WARM_TICKS: usize = 60;
const SAMPLED_TICKS: usize = 960;
const HOP_TICKS: usize = 240;
const CROWDS: [usize; 2] = [32, 128];

struct Ridge {
    side_deg: f32,
    /// The sides are part of the navmesh.
    sides_walkable: bool,
}

impl Ridge {
    fn height(&self, x: f32) -> f32 {
        let from_edge = (x - FLOOR_X).min(LEVEL_X - FLOOR_X - x);
        from_edge.clamp(0.0, SIDE_X) * self.side_deg.to_radians().tan()
    }

    fn on_side(&self, x: f32) -> bool {
        let from_edge = (x - FLOOR_X).min(LEVEL_X - FLOOR_X - x);
        (0.0..SIDE_X).contains(&from_edge)
    }

    fn graph(&self) -> NavGraph {
        let tile_x = |tx: u32| (tx as f32 + 0.5) * TILE;
        let mut section =
            tile_grid_section((LEVEL_X / TILE) as u32, (LEVEL_Z / TILE) as u32, |tx, _| {
                self.sides_walkable || !self.on_side(tile_x(tx))
            });
        section.max_slope_deg = 70.0;
        for region in &mut section.regions {
            // Cells are 1 m, and a region spans the heights of its cells' centres.
            let ends = [region.x0 as f32 + 0.5, region.x1 as f32 - 0.5].map(|x| self.height(x));
            region.floor_y_min = ends[0].min(ends[1]);
            region.floor_y_max = ends[0].max(ends[1]);
            if self.on_side(0.5 * (region.x0 + region.x1) as f32) {
                region.slope_deg = self.side_deg;
            }
        }
        for portal in &mut section.portals {
            portal.left[1] = self.height(portal.left[0]);
            portal.right[1] = self.height(portal.right[0]);
        }
        NavGraph::from_section(&section)
    }

    fn collision(&self) -> CollisionWorld {
        let edges = [
            -1.0,
            FLOOR_X,
            FLOOR_X + SIDE_X,
            FLOOR_X + SIDE_X + TOP_X,
            FLOOR_X + 2.0 * SIDE_X + TOP_X,
            LEVEL_X + 1.0,
        ];
        let points = edges
            .iter()
            .flat_map(|&x| {
                [-1.0, LEVEL_Z + 1.0].map(|z| Vec3::new(x, self.height(x.clamp(0.0, LEVEL_X)), z))
            })
            .collect();
        let triangles = (0..edges.len() as u32 - 1)
            .flat_map(|i| {
                let a = 2 * i;
                [[a, a + 2, a + 3], [a, a + 3, a + 1]]
            })
            .collect();
        CollisionWorld::from_triangles_for_test(points, triangles)
    }

    fn rest(&self, x: f32, z: f32) -> Vec3 {
        Vec3::new(x, self.height(x) + chaser_rest_y(), z)
    }
}

struct Crowd {
    label: &'static str,
    ridge: Ridge,
    /// Full-speed angles handed out in turn.
    climb_angles: &'static [f32],
    player_hops: bool,
}

const SCENARIOS: [Crowd; 4] = [
    Crowd {
        label: "climb",
        ridge: Ridge {
            side_deg: 30.0,
            sides_walkable: true,
        },
        climb_angles: &[50.0],
        player_hops: true,
    },
    Crowd {
        label: "out of reach, cliff",
        ridge: Ridge {
            side_deg: 65.0,
            sides_walkable: false,
        },
        climb_angles: &[35.0],
        player_hops: false,
    },
    Crowd {
        label: "out of reach, alike",
        ridge: Ridge {
            side_deg: 65.0,
            sides_walkable: true,
        },
        climb_angles: &[35.0],
        player_hops: false,
    },
    Crowd {
        label: "out of reach, mixed",
        ridge: Ridge {
            side_deg: 65.0,
            sides_walkable: true,
        },
        climb_angles: &[30.0, 35.0, 40.0],
        player_hops: false,
    },
];

fn run_crowd(crowd: &Crowd, size: usize) {
    let nav = crowd.ridge.graph();
    let collision = crowd.ridge.collision();
    let factions = crossfire_factions();
    let sentiment = RefCell::new(FactionSentimentState::default());
    let doors = ArenaDoors::from_env();
    let world = World {
        nav: &nav,
        collision: &collision,
        factions: &factions,
        sentiment: &sentiment,
        doors: &doors,
    };
    let mut reg = EntityRegistry::new();
    let mut runtime = runtime_for(true);
    let mut tiers = TierLevel::single_cell();
    let top = LEVEL_X * 0.5;
    let player = spawn_player(&mut reg, crowd.ridge.rest(top, LEVEL_Z * 0.5));

    let engaged = engaged_graph(
        "engage",
        vec![("engage", activity("walk", MotionVerb::ChaseTarget, None))],
    );
    let mut rng = Lcg(42);
    for k in 0..size {
        let x = FLOOR_X - 4.0 - rng.next() * 30.0;
        let x = if k % 2 == 0 { x } else { LEVEL_X - x };
        let at = crowd.ridge.rest(x, 4.0 + rng.next() * (LEVEL_Z - 8.0));
        let npc = spawn_engaged(&mut reg, at, &engaged, "engage");
        let mut brain = reg.get_component::<BrainComponent>(npc).unwrap().clone();
        brain.acquired_target = Some(player);
        reg.set_component(npc, brain).unwrap();
        let angle = crowd.climb_angles[k % crowd.climb_angles.len()];
        let mut agent = enemy_agent(&reg, npc);
        agent.slopes = Arc::new(SlopeParams::validated(Some(angle), None).unwrap());
        reg.set_component(npc, agent).unwrap();
    }

    let (mut ai, mut steering) = (Vec::new(), Vec::new());
    let (mut replans, mut on_sides) = (0u64, 0usize);
    for tick in 0..WARM_TICKS + SAMPLED_TICKS {
        let x = if crowd.player_hops {
            [FLOOR_X * 0.75, top, LEVEL_X - FLOOR_X * 0.75, top][tick / HOP_TICKS % 4]
        } else {
            top
        };
        let (x, z) = orbit(tick, Vec3::new(x, 0.0, LEVEL_Z * 0.5));
        let mut transform = *reg.get_component::<Transform>(player).unwrap();
        transform.position = crowd.ridge.rest(x, z);
        reg.set_component(player, transform).unwrap();

        let mut cost = ai_stage(
            &mut reg,
            &mut runtime,
            Some(&mut tiers),
            &[player],
            &world,
            None,
        );
        steering_stage(&mut reg, Some(&tiers), &world, &mut cost);
        if tick < WARM_TICKS {
            continue;
        }
        ai.push(cost.ai);
        steering.push(cost.steering);
        replans += u64::from(cost.steer.replans);
        on_sides += reg
            .iter_with_kind(postretro_entities::ComponentKind::Brain)
            .filter(|(id, _)| {
                let at = reg.get_component::<Transform>(*id).unwrap().position;
                crowd.ridge.on_side(at.x)
            })
            .count();
    }

    let line = |times: &mut Vec<Duration>| {
        times.sort_unstable();
        let mean = ms(times.iter().sum::<Duration>()) / times.len() as f64;
        let Spread { p50, worst } = Spread::of(times);
        let p95 = ms(percentile(times, 0.95));
        format!("mean {mean:.3} p50 {p50:.3} p95 {p95:.3} worst {worst:.3} ms")
    };
    eprintln!(
        "[SlopeCrowd] {:<20} {size:>3} enemies, {} regions | ai {} | steering {} | replans/tick {:.2} | on a side {:.1}",
        crowd.label,
        nav.regions().len(),
        line(&mut ai),
        line(&mut steering),
        replans as f64 / SAMPLED_TICKS as f64,
        on_sides as f64 / SAMPLED_TICKS as f64,
    );
}

#[test]
#[ignore = "measurement: run release with --ignored --nocapture --test-threads=1"]
fn slope_crowd_row() {
    for crowd in &SCENARIOS {
        for size in CROWDS {
            run_crowd(crowd, size);
        }
    }
}
