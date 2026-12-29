// Manual measurement: what the lookup behind the sweep and splash pays to catch
// up once every body has moved, apart from what a query itself costs. It asserts
// that the crowd moves and is found, and prints.
// See: context/lib/entity_model.md §7 · context/lib/testing_guide.md §3 (Resource bounds)
//
// Run release, single-threaded, nothing heavy beside it:
//   cargo test --release -p postretro-sim --lib lookup_upkeep_row -- --ignored --nocapture --test-threads=1
// `POSTRETRO_UPKEEP_ROUNDS` overrides the sampled rounds for a quick look.
//
// Each round writes every body's `Transform` and then runs one sword's reach of
// query twice. The first catches up on all the writes and answers; the second
// only answers. Their difference is the upkeep.

use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use postretro_model::ModelHandle;
use postretro_model::gltf_loader::JointZone;
use postretro_model::skeleton::{Joint, RestLocal, Skeleton};
use postretro_render_data::cone_frustum::Aabb;

use super::*;
use crate::scripting_systems::hit_zones::ModelHitZones;
use crate::scripting_systems::hittable_lookup::for_each_hittable_near;

const CROWDS: [usize; 2] = [200, 2_000];
/// One body to 8 m² of floor, whatever the crowd.
const SPACING: f32 = 2.828_427;
const WARM_ROUNDS: usize = 200;
const SAMPLED_ROUNDS: usize = 4_000;
const REACH: f32 = 2.5;
const FRAME_US: f64 = 1.0e6 / 60.0;
const MODEL: &str = "upkeep_mob";
/// As many as the dev `decraniated` mob has.
const JOINTS: usize = 26;
const ZONES: usize = 11;

/// How far a body moves in a round.
#[derive(Clone, Copy)]
enum Step {
    /// 4 m/s for one tick: few bodies leave their 4 m cell.
    Walk,
    /// One whole cell: every body changes list. No play does this.
    CrossCell,
}

impl Step {
    fn metres(self) -> f32 {
        match self {
            Self::Walk => 4.0 / 60.0,
            Self::CrossCell => 4.0,
        }
    }
}

#[derive(Clone, Copy)]
enum Volume {
    Hitbox,
    /// The bound of a model with hit zones, which costs more to derive.
    Zoned,
}

fn zoned_store() -> HitZoneStore {
    let joint = |index: usize| Joint {
        parent: index.checked_sub(1),
        inverse_bind: glam::Mat4::IDENTITY.to_cols_array_2d(),
        rest_local: RestLocal::default(),
    };
    let zone = |index: usize| {
        (index < ZONES).then(|| JointZone {
            tag: "torso".to_string(),
            radius: Some(0.12),
        })
    };
    let half = Vec3::new(0.5, 0.95, 0.5);
    let model = ModelHitZones::for_test(
        Arc::new(Skeleton {
            joints: (0..JOINTS).map(joint).collect(),
        }),
        Arc::new(Vec::new()),
        (0..JOINTS).map(zone).collect(),
        Default::default(),
        Some(Aabb {
            min: -half,
            max: half,
        }),
        Vec::new(),
        Default::default(),
    );
    let mut store = HitZoneStore::new();
    store.insert_for_test(ModelHandle::from(MODEL), model);
    store
}

struct Crowd {
    registry: EntityRegistry,
    zones: HitZoneStore,
    /// Each body, where it started, and the way it walks.
    bodies: Vec<(EntityId, Vec3, Vec3)>,
}

impl Crowd {
    fn new(count: usize, volume: Volume) -> Self {
        let mut registry = EntityRegistry::new();
        let side = (count as f32).sqrt().ceil() as usize;
        let bodies = (0..count)
            .map(|index| {
                let place = Vec3::new((index % side) as f32, 0.0, (index / side) as f32) * SPACING;
                let body = registry.spawn(Transform {
                    position: place,
                    ..Transform::default()
                });
                let mut health = cube_health(0.35);
                health.hitbox.as_mut().unwrap().half_extents.y = 0.9;
                registry.set_component(body, health).unwrap();
                if matches!(volume, Volume::Zoned) {
                    let mesh = MeshComponent::stateless(MODEL.into());
                    registry.set_component(body, mesh).unwrap();
                }
                let (sin, cos) = (index as f32 * 2.399_963).sin_cos();
                (body, place, Vec3::new(cos, 0.0, sin))
            })
            .collect();
        Self {
            registry,
            zones: match volume {
                Volume::Hitbox => HitZoneStore::new(),
                Volume::Zoned => zoned_store(),
            },
            bodies,
        }
    }

    /// Move every body one `step`: out and back, so the density holds. Returns
    /// how many left their 4 m cell.
    fn advance(&mut self, round: usize, step: Step) -> usize {
        let place_at = |round: usize, home: Vec3, way: Vec3| match step {
            Step::Walk => {
                let leg = round % 60;
                home + way * step.metres() * leg.min(60 - leg) as f32
            }
            Step::CrossCell => home + Vec3::X * step.metres() * (round % 2) as f32,
        };
        let cell = |place: Vec3| ((place.x / 4.0).floor(), (place.z / 4.0).floor());
        let mut crossed = 0;
        for &(body, home, way) in &self.bodies {
            let (from, to) = (place_at(round, home, way), place_at(round + 1, home, way));
            assert_ne!(from, to, "every body moves");
            crossed += usize::from(cell(from) != cell(to));
            move_to(&mut self.registry, body, to);
        }
        crossed
    }

    /// One swing's worth of query from the middle of the crowd.
    fn query(&self) -> (Duration, usize) {
        let side = (self.bodies.len() as f32).sqrt().ceil() * SPACING;
        let centre = Vec3::new(side * 0.5, 0.0, side * 0.5);
        let mut found = 0;
        let start = Instant::now();
        for_each_hittable_near(
            &self.registry,
            &self.zones,
            centre - REACH,
            centre + REACH,
            |id, volume| {
                black_box((id, volume));
                found += 1;
            },
        );
        (start.elapsed(), found)
    }
}

fn us(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1.0e6
}

/// Median, 99th percentile and worst, in microseconds.
fn spread(times: &mut [Duration]) -> [f64; 3] {
    times.sort_unstable();
    let last = times.len() - 1;
    [last / 2, last * 99 / 100, last].map(|at| us(times[at]))
}

#[test]
#[ignore = "manual measurement; run release, single-threaded, on a quiet machine"]
fn lookup_upkeep_row() {
    let rounds = std::env::var("POSTRETRO_UPKEEP_ROUNDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(SAMPLED_ROUNDS);
    println!("[Melee] lookup upkeep, {rounds} rounds each; a frame is {FRAME_US:.0} µs");
    for (label, volume, step) in [
        ("hitbox, walking", Volume::Hitbox, Step::Walk),
        ("zoned model, walking", Volume::Zoned, Step::Walk),
        ("hitbox, crossing a cell", Volume::Hitbox, Step::CrossCell),
    ] {
        for count in CROWDS {
            let mut crowd = Crowd::new(count, volume);
            let (mut settles, mut queries) = (Vec::new(), Vec::new());
            let (mut crossed, mut found) = (0, 0);
            for round in 0..WARM_ROUNDS + rounds {
                let leaving = crowd.advance(round, step);
                let (first, first_found) = crowd.query();
                let (second, second_found) = crowd.query();
                assert_eq!(first_found, second_found, "the same answer twice");
                if round >= WARM_ROUNDS {
                    settles.push(first.saturating_sub(second));
                    queries.push(second);
                    crossed += leaving;
                    found += second_found;
                }
            }
            assert!(found > 0, "the query meets someone");
            let [p50, p99, worst] = spread(&mut settles);
            let [query_p50, query_p99, _] = spread(&mut queries);
            println!(
                "[Melee] {label:<23} | {count:>4} bodies | upkeep p50 {p50:>6.1} p99 {p99:>6.1} \
                 worst {worst:>6.1} µs, {:>5.1} ns a body, {:>4.2}% of a frame | query p50 \
                 {query_p50:>5.2} p99 {query_p99:>5.2} µs, {:.1} found | {:.1}% change cell",
                p50 * 1.0e3 / count as f64,
                p50 * 100.0 / FRAME_US,
                found as f64 / rounds as f64,
                crossed as f64 * 100.0 / (rounds * count) as f64,
            );
        }
    }
}
