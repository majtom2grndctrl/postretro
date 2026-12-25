// Sorted-stage order against a brute-force one: rays from the eye through
// random flat units, seeded, so every run checks the same scenes.
// See: context/lib/testing_guide.md

use glam::Vec3;

use super::tests::{draw_order, quad, view_proj};
use super::{SortedStageOrder, UnitOutline};

/// Depth gaps under this, metres, are too close to call an order wrong by.
const CLEAR_GAP: f32 = 0.01;

/// Depth gaps over this, metres, still put one unit in front: a corner poking a
/// few millimetres through another unit tangles the pair.
const ANY_GAP: f32 = 1.0e-4;

/// SplitMix64, so the scenes never move.
struct Seeded(u64);

impl Seeded {
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn within(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }

    fn point(&mut self, low: Vec3, high: Vec3) -> Vec3 {
        Vec3::new(
            self.within(low.x, high.x),
            self.within(low.y, high.y),
            self.within(low.z, high.z),
        )
    }
}

/// Axis-square, upright or free parallelograms ahead of the eye, a level one
/// among them now and then.
fn scene(random: &mut Seeded, count: usize) -> Vec<UnitOutline> {
    (0..count)
        .map(|_| {
            let corner = random.point(Vec3::new(-4.0, -1.5, -9.0), Vec3::new(3.0, 1.5, -1.0));
            let (long, tall) = (random.within(0.4, 5.0), random.within(0.3, 2.5));
            match (random.unit() * 4.0) as u32 {
                0 => quad(corner, Vec3::X * long, Vec3::Y * tall),
                1 => quad(corner, Vec3::X * long, Vec3::Z * tall),
                2 => {
                    let turn = glam::Quat::from_rotation_y(random.within(0.0, 6.3));
                    quad(corner, turn * Vec3::X * long, Vec3::Y * tall)
                }
                _ => {
                    let u = random.point(Vec3::NEG_ONE, Vec3::ONE).normalize_or(Vec3::X);
                    quad(corner, u * long, u.any_orthonormal_vector() * tall)
                }
            }
        })
        .collect()
}

/// How far along `ray` from `eye` it meets the unit.
fn hit(unit: &UnitOutline, eye: Vec3, ray: Vec3) -> Option<f32> {
    let shape = unit.as_unit();
    let slope = shape.normal.dot(ray);
    let t = shape.normal.dot(shape.point - eye) / slope;
    if !t.is_finite() || t <= 0.0 {
        return None;
    }
    let p = eye + ray * t;
    let ring = shape.corners;
    let (mut left, mut right) = (false, false);
    for (i, &a) in ring.iter().enumerate() {
        let side = (ring[(i + 1) % ring.len()] - a)
            .cross(p - a)
            .dot(shape.normal);
        left |= side > 0.0;
        right |= side < 0.0;
    }
    (left != right).then_some(t)
}

/// `[under][over]`, the widest depth gap by which a ray through `samples`
/// random points of either unit shows the second nearer, 0 where none does.
fn sampled_order(
    units: &[UnitOutline],
    eye: Vec3,
    target: Vec3,
    samples: usize,
    random: &mut Seeded,
) -> Vec<Vec<f32>> {
    let view_proj = view_proj(eye, target);
    let mut under = vec![vec![0.0_f32; units.len()]; units.len()];
    for (i, unit) in units.iter().enumerate() {
        let &[a, b, _, d] = unit.as_unit().corners else {
            panic!("the scene is made of parallelograms");
        };
        for _ in 0..samples {
            let p = a + (b - a) * random.unit() + (d - a) * random.unit();
            let clip = view_proj * p.extend(1.0);
            if clip.z < 0.0 || clip.x.abs() > clip.w || clip.y.abs() > clip.w {
                continue;
            }
            let ray = p - eye;
            for (j, other) in units.iter().enumerate() {
                let Some(t) = hit(other, eye, ray).filter(|_| i != j) else {
                    continue;
                };
                let nearer = view_proj * (eye + ray * t).extend(1.0);
                let gap = (t - 1.0) * ray.length();
                if gap > 0.0 {
                    under[j][i] = under[j][i].max(gap);
                } else if nearer.z >= 0.0 {
                    under[i][j] = under[i][j].max(-gap);
                }
            }
        }
    }
    under
}

/// Whether `to` is reachable from `from`, each step over a unit in front by
/// any gap a ray can tell.
fn reaches(under: &[Vec<f32>], from: usize, to: usize) -> bool {
    let mut seen = vec![false; under.len()];
    let mut next = vec![from];
    while let Some(at) = next.pop() {
        for (over, &gap) in under[at].iter().enumerate() {
            if gap > ANY_GAP && !seen[over] {
                seen[over] = true;
                next.push(over);
            }
        }
    }
    seen[to]
}

#[test]
fn order_is_true_at_every_sampled_ray_outside_a_ring() {
    let mut random = Seeded(0x5ee7_4209);
    let mut order = SortedStageOrder::default();
    let (mut pairs_checked, mut rings_met) = (0, 0);
    for scene_index in 0..150 {
        let count = 3 + scene_index % 8;
        let units = scene(&mut random, count);
        let eye = random.point(Vec3::new(-2.0, -1.0, 0.0), Vec3::new(2.0, 2.0, 2.0));
        let target = random.point(Vec3::new(-1.0, -0.5, -6.0), Vec3::new(1.0, 0.5, -4.0));
        let drawn = draw_order(&mut order, &units, eye, target);
        let place = |unit: usize| drawn.iter().position(|&id| id == unit as u32);

        let mut under = sampled_order(&units, eye, target, 400, &mut random);
        let mut refined = false;
        for a in 0..count {
            for b in 0..count {
                if under[a][b] <= CLEAR_GAP {
                    continue;
                }
                let (first, second) = (
                    place(a).unwrap_or_else(|| panic!("scene {scene_index}: {a} is in view")),
                    place(b).unwrap_or_else(|| panic!("scene {scene_index}: {b} is in view")),
                );
                if first < second {
                    pairs_checked += 1;
                    continue;
                }
                // Only a ring excuses it. A thin overlap can close one that a
                // sparse sample misses, so look closer before calling it.
                if !reaches(&under, b, a) && !refined {
                    let closer = sampled_order(&units, eye, target, 20_000, &mut random);
                    for (row, closer) in under.iter_mut().zip(closer) {
                        for (gap, closer) in row.iter_mut().zip(closer) {
                            *gap = gap.max(closer);
                        }
                    }
                    refined = true;
                }
                assert!(
                    reaches(&under, b, a),
                    "scene {scene_index}: {b} is nearer than {a} at a shared ray, yet draws \
                     first in {drawn:?} from {eye}"
                );
                rings_met += 1;
            }
        }
    }
    assert!(pairs_checked > 300, "{pairs_checked} ordered pairs met");
    assert!(rings_met > 0, "the scenes hold rings");
}
