// What the blind check costs a player on baked maps, to rerun by hand.
// See: context/lib/testing_guide.md §Resource bounds
//
// Ignored. Reads POSTRETRO_BLIND_COST_PRL: `.prl` paths parted by commas, a seam
// pair as `a.prl+b.prl`. From the workspace root, release, one thread:
//
//   POSTRETRO_BLIND_COST_PRL=content/dev/maps/airlock-seam-a.prl+content/dev/maps/airlock-seam-b.prl \
//     cargo test --release -p postretro-visibility blind_cost -- --ignored --nocapture --test-threads=1
//
// On a pair, eyes stand on a 0.5 m grid, at two heights, wherever the first
// map's seam cells are; each walks there and, mapped by the landmarks, in the
// second map, as one player's check does. On one map alone, every open cell's
// centre walks all six faces with every cell in the set, so none stops early.
// Each figure is the best of three runs of one eye, with every sealing door
// shut and again with every door open.

use std::path::Path;
use std::time::{Duration, Instant};

use glam::{Quat, Vec3};
use postretro_level_loader::{LevelWorld, load_prl};

use super::{Blind, blind};
use crate::region_walk::PortalWalkScratch;

const ENV: &str = "POSTRETRO_BLIND_COST_PRL";
const STEP: f32 = 0.5;
const EYE_HEIGHTS: [f32; 2] = [1.0, 1.6];

struct Side {
    world: LevelWorld,
    cells: Vec<u32>,
    landmark: (Vec3, f32),
}

impl Side {
    /// `path`'s seam `name`, or its first seamless one.
    fn load(path: &str, name: Option<&str>) -> (Self, String) {
        let world = load_prl(path).unwrap_or_else(|err| panic!("{path}: {err}"));
        let windows = world.seam_windows.as_ref().expect("a map with a seam");
        let record = windows
            .records
            .iter()
            .find(|record| {
                let seam = &world.seams.seams[record.seam_index as usize];
                name.is_none_or(|name| seam.name == name)
            })
            .unwrap_or_else(|| panic!("{path} has no seam {name:?}"));
        let seam = &world.seams.seams[record.seam_index as usize];
        let cells = record.seam_cells.clone();
        let landmark = (Vec3::from(seam.landmark_origin), seam.landmark_yaw);
        let name = seam.name.clone();
        let side = Self {
            world,
            cells,
            landmark,
        };
        (side, name)
    }

    /// Every portal a door seals, shut; or all open.
    fn doors(&self, shut: bool) -> Vec<bool> {
        doors(&self.world, shut)
    }
}

fn doors(world: &LevelWorld, shut: bool) -> Vec<bool> {
    let mut blocked = vec![false; world.portals.len()];
    if shut {
        for mover in &world.kinematic_geometry.movers {
            for &portal in &mover.sealed_portal_ids {
                blocked[portal as usize] = true;
            }
        }
    }
    blocked
}

fn time(mut walk: impl FnMut() -> Blind) -> (Duration, Blind) {
    (0..3)
        .map(|_| {
            let started = Instant::now();
            let answer = walk();
            (started.elapsed(), answer)
        })
        .min_by_key(|(took, _)| *took)
        .expect("three runs")
}

/// Eyes in the seam's cells, on the grid.
fn eyes(side: &Side) -> Vec<Vec3> {
    let mut eyes = Vec::new();
    for &id in &side.cells {
        let cell = &side.world.cells[id as usize];
        let (min, max) = (cell.bounds_min, cell.bounds_max);
        let steps = |from: f32, to: f32| ((to - from) / STEP) as usize;
        for i in 0..=steps(min.x, max.x) {
            for k in 0..=steps(min.z, max.z) {
                for height in EYE_HEIGHTS {
                    let offset = Vec3::new(i as f32, 0.0, k as f32) * STEP;
                    let eye = min + offset + Vec3::new(0.1, height, 0.1);
                    if side.world.locate_cell(eye) == id as usize {
                        eyes.push(eye);
                    }
                }
            }
        }
    }
    eyes
}

fn report(label: &str, times: &[Duration], blind: usize) {
    let total: Duration = times.iter().sum();
    let micros = |time: Duration| time.as_secs_f64() * 1e6;
    println!(
        "{label:52} {:6} eyes  {blind:6} blind  average {:7.1} us  worst {:7.1} us",
        times.len(),
        micros(total) / times.len() as f64,
        micros(times.iter().copied().max().expect("an eye")),
    );
}

#[test]
#[ignore = "timing over baked maps, by hand"]
fn blind_cost_per_player_on_baked_maps() {
    let paths = std::env::var(ENV).unwrap_or_else(|_| panic!("set {ENV}"));
    let mut scratch = PortalWalkScratch::new();
    for entry in paths.split(',') {
        let stem = |path: &str| Path::new(path).file_stem().unwrap().to_owned();
        for shut in [true, false] {
            let state = if shut { "doors shut" } else { "doors open" };
            let Some((a, b)) = entry.split_once('+') else {
                let world = load_prl(entry).unwrap_or_else(|err| panic!("{entry}: {err}"));
                let every: Vec<u32> = (0..world.cells.len() as u32).collect();
                let doors = doors(&world, shut);
                let open = world.cells.iter().filter(|c| !c.is_solid && !c.is_exterior);
                let mut walked = Vec::new();
                let mut blinds = 0;
                for cell in open {
                    let eye = (cell.bounds_min + cell.bounds_max) * 0.5;
                    let (took, answer) = time(|| blind(eye, &every, &world, &doors, &mut scratch));
                    walked.push(took);
                    blinds += usize::from(answer == Blind::Blind);
                }
                report(
                    &format!("{:?}, one full walk, {state}", stem(entry)),
                    &walked,
                    blinds,
                );
                continue;
            };
            let (from, name) = Side::load(a, None);
            let (to, _) = Side::load(b, Some(&name));
            let (from_doors, to_doors) = (from.doors(shut), to.doors(shut));
            let turn = Quat::from_rotation_y(to.landmark.1 - from.landmark.1);
            let mut walked = Vec::new();
            let mut blinds = 0;
            for eye in eyes(&from) {
                let there = to.landmark.0 + turn * (eye - from.landmark.0);
                let (here, near) =
                    time(|| blind(eye, &from.cells, &from.world, &from_doors, &mut scratch));
                let (beyond, far) =
                    time(|| blind(there, &to.cells, &to.world, &to_doors, &mut scratch));
                walked.push(here + beyond);
                blinds += usize::from([near, far] == [Blind::Blind; 2]);
            }
            report(
                &format!("{:?} into {:?}, {state}", stem(a), stem(b)),
                &walked,
                blinds,
            );
        }
    }
}
