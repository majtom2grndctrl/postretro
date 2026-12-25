// The texel rules through the whole reference: what a sky pixel shows, looking along a direction.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Texels)

use super::super::description::{Driven, Helper, HelperRule, LayerKind, SkyImageFormat};
use super::super::place::{bearing, right_of};
use super::super::test_fixtures::{self as fixtures, CLOUDS, STRIKE};
use super::*;

fn look(degrees: f32, up: f32) -> Vec3 {
    (bearing(degrees) + Vec3::Y * up).normalize()
}

struct Looker {
    level: LevelSky,
    packed: PackedSky,
    controls: Vec<f32>,
    eye: Vec3,
    motion: SkyMotion,
    skipping: bool,
}

impl Looker {
    fn new(level: LevelSky) -> Self {
        Self {
            packed: PackedSky::new(&level),
            controls: level.start_values(),
            eye: level.skies[0].anchor,
            motion: SkyMotion::default(),
            skipping: true,
            level,
        }
    }

    fn sees(&self, way: Vec3) -> Vec3 {
        let view = SkyView {
            eye: self.eye,
            seconds: 0.0,
            controls: &self.controls,
            plays: &[],
            skipping: self.skipping,
        };
        let frame = SkyFrame::pack(&self.packed.plans[0], 0, &self.motion, &view);
        let ray = Ray {
            way,
            right: Vec3::ZERO,
            down: Vec3::ZERO,
        };
        shade(&self.packed.images, &self.packed.skip, &frame, &ray)
    }

    fn backdrop_only(&self) -> Self {
        let mut level = self.level.clone();
        level.skies[0].layers.clear();
        let mut bare = Self::new(level);
        bare.controls.clone_from(&self.controls);
        bare
    }
}

/// Every direction worth a look: the whole ring, from below the horizon up.
fn directions() -> impl Iterator<Item = Vec3> {
    (0..72).flat_map(|turn| (-2..18).map(move |up| look(turn as f32 * 5.0 + 0.7, up as f32 * 0.17)))
}

fn same(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() < 1.0e-6
}

#[test]
fn skipping_changes_no_colour_at_any_moment() {
    for leans in [0.0, 130.0] {
        let mut looker = Looker::new(fixtures::every_rule(leans));
        looker.eye += Vec3::new(9.0, 2.0, -14.0);
        for (name, controls) in fixtures::MOMENTS {
            looker.controls = controls.to_vec();
            looker.motion.advance_to(77.7, &looker.level, &controls);
            for way in directions() {
                looker.skipping = true;
                let skipped = looker.sees(way);
                looker.skipping = false;
                assert_eq!(skipped, looker.sees(way), "{name}, along {way}");
            }
        }
    }
}

// The falling texels lie 23 to 56 degrees left of the ring's middle: columns 8
// to 15 of 32, at 11.25 degrees each.
#[test]
fn a_control_on_visible_takes_only_the_texels_painted_in_its_map() {
    let mut looker = Looker::new(fixtures::skyline());
    looker.controls[0] = 0.0;
    let bare = looker.backdrop_only();
    for column in 0..32 {
        let turned = -(column as f32 + 0.5 - 16.0) * 11.25;
        let way = look(turned, -0.4);
        let gone = same(looker.sees(way), bare.sees(way));
        assert_eq!(gone, (8..16).contains(&column), "column {column}");
    }
}

#[test]
fn below_its_image_a_ring_goes_on_as_its_bottom_row() {
    let looker = Looker::new(fixtures::skyline());
    let foot = looker.sees(look(10.0, -0.05));
    assert!(same(foot, looker.sees(look(10.0, -3.0))));
}

#[test]
fn a_ring_shifts_by_its_distance_and_stops_at_half_of_it() {
    let mut level = fixtures::skyline();
    level.images[0] = fixtures::image(SkyImageFormat::Colour, [32, 16], |x, _| {
        [(x * 8) as u8, 0, 0, 255]
    });
    level.skies[0].layers[0].glow_image = None;
    let mut looker = Looker::new(level.clone());
    let anchor = looker.eye;
    let ahead = look(-3.0, 0.0);
    let from_anchor = looker.sees(ahead);
    // Half the distance to the right: what stood 27 degrees right is ahead.
    looker.eye = anchor + right_of(0.0) * 25.0;
    let moved = looker.sees(ahead);
    assert!(!same(from_anchor, moved));
    looker.eye = anchor + right_of(0.0) * 400.0;
    assert!(same(moved, looker.sees(ahead)), "it stops at half");

    let LayerKind::Horizon { distance, .. } = &mut level.skies[0].layers[0].kind else {
        unreachable!("the skyline is a ring");
    };
    *distance = 0.0;
    let mut unplaced = Looker::new(level);
    let still = unplaced.sees(ahead);
    unplaced.eye += Vec3::new(300.0, 0.0, 90.0);
    assert!(same(still, unplaced.sees(ahead)));
}

#[test]
fn moving_the_whole_level_changes_no_colour() {
    let mut level = fixtures::every_rule(40.0);
    level.skies[0].anchor = Vec3::ZERO;
    let here = Looker::new(level.clone());
    let away = Vec3::new(512.0, -64.0, 2048.0);
    level.skies[0].anchor = away;
    let there = Looker::new(level);
    for way in directions() {
        assert!(same(here.sees(way), there.sees(way)), "along {way}");
    }
}

#[test]
fn a_tilt_of_zero_draws_as_none_whatever_its_facing() {
    let level_deck = |facing| {
        let mut level = fixtures::every_rule(facing);
        for layer in &mut level.skies[0].layers {
            if let LayerKind::Overhead { tilt, .. } = &mut layer.kind {
                *tilt = 0.0;
            }
        }
        Looker::new(level)
    };
    let (one, other) = (level_deck(0.0), level_deck(230.0));
    for way in directions() {
        assert!(same(one.sees(way), other.sees(way)), "along {way}");
    }
}

/// One white leaning sheet over a black sky.
fn white_sheet(tilt: f32, facing: f32) -> Looker {
    let mut level = fixtures::every_rule(facing);
    level.images[2] = fixtures::image(SkyImageFormat::Colour, [32, 32], |_, _| [255; 4]);
    let sky = &mut level.skies[0];
    (sky.zenith, sky.horizon) = (Vec3::ZERO, Vec3::ZERO);
    sky.city_glow = Vec3::ZERO;
    let mut sheet = sky.layers[1].clone();
    sheet.kind = LayerKind::Overhead {
        height: 400.0,
        texel: 14.0,
        tilt,
        facing,
    };
    sheet.visible.clear();
    sky.layers = vec![sheet];
    Looker::new(level)
}

#[test]
fn a_tilted_sheet_meets_the_horizon_it_faces_and_leaves_the_other_side_clear() {
    for facing in [0.0, 75.0, 200.0, 310.0] {
        let looker = white_sheet(30.0, facing);
        let shows = |turned: f32, up: f32| looker.sees(look(facing + turned, up)) != Vec3::ZERO;
        assert!(shows(0.0, 0.01), "down to the horizon at {facing}");
        assert!(!shows(0.0, -0.01), "nothing below the horizon at {facing}");
        // The high side is clear under 30 degrees: a rise of 0.577.
        assert!(!shows(180.0, 0.55), "clear below the sheet at {facing}");
        assert!(shows(180.0, 0.9), "and there above it at {facing}");
    }
}

#[test]
fn an_overhead_sheet_comes_no_nearer_than_half_its_distance() {
    for tilt in [0.0, 30.0] {
        let mut looker = white_sheet(tilt, 0.0);
        looker.level.images[2] = fixtures::every_rule(0.0).images[2].clone();
        looker.packed = PackedSky::new(&looker.level);
        let normal = place_normal(tilt);
        let distance = 400.0 * tilt.to_radians().cos();
        let anchor = looker.eye;
        looker.eye = anchor + normal * (distance * 0.5);
        let seen: Vec<Vec3> = directions().map(|way| looker.sees(way)).collect();
        looker.eye = anchor + normal * (distance * 3.0);
        for (way, seen) in directions().zip(seen) {
            assert!((looker.sees(way) - seen).length() < 1.0e-3, "along {way}");
        }
    }
}

fn place_normal(tilt: f32) -> Vec3 {
    super::super::place::Sheet::new(400.0, tilt, 0.0).normal
}

#[test]
fn after_half_a_cell_of_drift_nothing_has_moved_and_after_one_it_has() {
    let mut looker = Looker::new(fixtures::every_rule(0.0));
    looker.level.skies[0].layers = vec![looker.level.skies[0].layers[2].clone()];
    // Cells of 12 m, sliding straight down the image.
    looker.level.skies[0].wind = 180.0;
    looker.level.skies[0].layers[0].speed = Driven::fixed(6.0);
    looker.packed = PackedSky::new(&looker.level);
    let still: Vec<Vec3> = directions().map(|way| looker.sees(way)).collect();
    looker
        .motion
        .advance_to(1.0, &looker.level, &looker.controls);
    let half: Vec<Vec3> = directions().map(|way| looker.sees(way)).collect();
    assert_eq!(still, half);
    looker
        .motion
        .advance_to(2.0, &looker.level, &looker.controls);
    let whole: Vec<Vec3> = directions().map(|way| looker.sees(way)).collect();
    assert_ne!(still, whole);
}

#[test]
fn a_thin_texel_goes_before_a_thick_one_painted_alike() {
    let mut level = fixtures::skyline();
    let alphas = |x: u32, _: u32| [255, 255, 255, if x < 16 { 60 } else { 250 }];
    level.images[0] = fixtures::image(SkyImageFormat::Colour, [32, 16], alphas);
    level.images[2] = fixtures::image(SkyImageFormat::Order, [32, 16], |_, _| [0; 4]);
    level.skies[0].layers[0].glow_image = None;
    let mut looker = Looker::new(level);
    // The control drives the backdrop too.
    let hidden = |looker: &Looker, turned| {
        let way = look(turned, 0.1);
        same(looker.sees(way), looker.backdrop_only().sees(way))
    };
    // A third into the stretch: past the thin texels' alpha, short of the thick.
    looker.controls[0] = 1.0 - texel::STRETCH / 3.0;
    assert!(hidden(&looker, 90.0) && !hidden(&looker, -90.0));
    looker.controls[0] = 0.0;
    assert!(hidden(&looker, 90.0) && hidden(&looker, -90.0));
}

#[test]
fn a_streak_lights_the_cloud_round_it_and_nothing_at_rest() {
    let mut level = fixtures::every_rule(0.0);
    level.skies[0].layers = vec![level.skies[0].layers[2].clone()];
    let mut looker = Looker::new(level);
    looker.controls[usize::from(STRIKE)] = 0.0;
    let rest: Vec<Vec3> = directions().map(|way| looker.sees(way)).collect();
    looker.controls[usize::from(STRIKE)] = 1.0;
    let over: Vec<Vec3> = directions().map(|way| looker.sees(way)).collect();
    assert_eq!(rest, over, "dark at both ends");
    looker.controls[usize::from(STRIKE)] = 0.3;
    let gains: Vec<f32> = directions()
        .zip(&rest)
        .map(|(way, rest)| (looker.sees(way) - *rest).max_element())
        .collect();
    assert!(gains.iter().filter(|&&gain| gain > 0.02).count() > 20);
}

#[test]
fn a_streak_shows_the_map_of_the_play_it_is_on() {
    let mut level = fixtures::every_rule(0.0);
    let mut other = level.images[5].clone();
    other.bytes.rotate_right(32 * 9);
    level.images.push(other);
    let second = (level.images.len() - 1) as u16;
    let streak: &mut Helper = &mut level.skies[0].layers[2].glow[0];
    assert!(matches!(streak.rule, HelperRule::Streak { .. }));
    streak.orders.push(fixtures::order(second));
    let packed = PackedSky::new(&level);
    let map = |plays: u32| {
        let view = SkyView {
            eye: level.skies[0].anchor,
            seconds: 0.0,
            controls: &[1.0, 1.0, 1.0, 0.4],
            plays: &[0, 0, 0, plays],
            skipping: true,
        };
        let frame = SkyFrame::pack(&packed.plans[0], 0, &SkyMotion::default(), &view);
        let first = frame.layers[2].helpers[0];
        frame.helpers[first as usize].map[0]
    };
    assert_ne!(map(0), map(1));
    assert_eq!(map(0), map(2));
}

#[test]
fn a_colour_in_a_direction_is_the_opening_skys_with_its_streak_dark() {
    let mut level = fixtures::every_rule(0.0);
    level.controls[usize::from(STRIKE)].start = 0.4;
    level.controls[usize::from(CLOUDS)].start = 0.7;
    let mut looker = Looker::new(level);
    looker.controls[usize::from(STRIKE)] = 0.0;
    for way in directions() {
        let baked = colour_in_direction(&looker.packed, &looker.level, 0, way);
        assert_eq!(baked, looker.sees(way), "along {way}");
    }
}
