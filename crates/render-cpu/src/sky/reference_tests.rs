// What a built level's sky shows along a direction: the harness, and the rules every layer shares.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Texels)

use postretro_level_format::coded_plane::BlockCodec;
use serde_json::json;

use super::super::place::{bearing, right_of};
use super::super::test_fixtures::{self as fixtures, Authored, CLOUDS, STRIKE, painted};
use super::*;

#[path = "reference_tests/ends.rs"]
mod ends;
#[path = "reference_tests/helpers.rs"]
mod helpers;
#[path = "reference_tests/sheets.rs"]
mod sheets;
#[path = "reference_tests/streaks.rs"]
mod streaks;

fn look(degrees: f32, up: f32) -> Vec3 {
    (bearing(degrees) + Vec3::Y * up).normalize()
}

/// One eye under a level's sky.
struct Looker {
    level: LevelSky,
    images: PackedImages,
    packed: PackedSky,
    motion: SkyMotion,
    controls: Vec<f32>,
    eye: Vec3,
    seconds: f64,
    plays: Vec<u32>,
    skipping: bool,
}

impl Looker {
    fn new(sky: &Authored) -> Self {
        let (level, images) = PackedImages::read(&sky.level());
        Self {
            packed: PackedSky::new(&level, &images.layout),
            images,
            motion: SkyMotion::default(),
            controls: level.start_values(),
            eye: sky.anchor.into(),
            seconds: 0.0,
            plays: Vec::new(),
            skipping: true,
            level,
        }
    }

    fn at(&mut self, seconds: f64) -> &mut Self {
        self.seconds = seconds;
        self.motion.advance_to(seconds, &self.level, &self.controls);
        self
    }

    fn frame(&self) -> SkyFrame {
        let controls = DrawnControls {
            plays: self.plays.clone(),
            ..DrawnControls::standing_at(self.controls.clone())
        };
        let view = SkyView {
            eye: self.eye,
            seconds: self.seconds,
            controls: &controls,
            skipping: self.skipping,
        };
        SkyFrame::pack(&self.packed.plans[0], 0, &self.motion, &view)
    }

    fn shade(&self, frame: &SkyFrame, ray: &Ray) -> Vec3 {
        shade(&self.images, &self.packed.skip, frame, ray)
    }

    fn sees(&self, way: Vec3) -> Vec3 {
        self.shade(&self.frame(), &toward(way))
    }

    /// What `way` shows with every layer gone.
    fn backdrop(&self, way: Vec3) -> Vec3 {
        let mut frame = self.frame();
        frame.counts[0] = 0;
        self.shade(&frame, &toward(way))
    }

    fn sees_all(&self) -> Vec<Vec3> {
        let frame = self.frame();
        directions()
            .map(|way| self.shade(&frame, &toward(way)))
            .collect()
    }
}

/// A ray no pixel widens: every texel's edge is hard.
fn toward(way: Vec3) -> Ray {
    Ray {
        way,
        right: Vec3::ZERO,
        down: Vec3::ZERO,
    }
}

/// Every direction worth a look: the whole ring, from below the horizon up.
fn directions() -> impl Iterator<Item = Vec3> {
    (0..72).flat_map(|turn| (-2..18).map(move |up| look(turn as f32 * 5.0 + 0.7, up as f32 * 0.17)))
}

fn same(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() < 1.0e-6
}

/// The way to column `column` of a full ring `width` texels round, `up` above
/// the horizon.
fn at_column(column: u32, width: u32, up: f32) -> Vec3 {
    let turn = 360.0 / width as f32;
    look((width as f32 * 0.5 - column as f32 - 0.5) * turn, up)
}

#[test]
fn skipping_changes_no_colour_at_any_moment() {
    for leans in [0.0, 130.0] {
        let mut looker = Looker::new(&fixtures::every_rule(leans));
        looker.eye += Vec3::new(9.0, 2.0, -14.0);
        for (name, controls) in fixtures::MOMENTS {
            looker.controls = controls.to_vec();
            looker.at(77.7);
            let whole = {
                looker.skipping = false;
                looker.sees_all()
            };
            looker.skipping = true;
            assert!(looker.sees_all() == whole, "{name}, leaning to {leans}");
        }
    }
}

// A streak in the clear sky, and nothing else: no class may hide it.
#[test]
fn skipping_leaves_a_streak_over_clear_sky() {
    for kind in [
        json!({ "kind": "overhead", "height": 200, "texel": 12 }),
        json!({ "kind": "horizon" }),
    ] {
        let mut sky = fixtures::every_rule(0.0);
        sky.keep_only(2);
        let glow = sky.layer(0)["glow"].clone();
        *sky.layer(0) = kind;
        sky.layer(0)["image"] = json!("clear");
        sky.layer(0)["glow"] = glow;
        sky.paint("clear", [32, 32], |_, _| fixtures::CLEAR);
        let mut looker = Looker::new(&sky);
        looker.controls[1] = 0.4;
        let skipped = looker.sees_all();
        looker.skipping = false;
        assert!(skipped == looker.sees_all());
        looker.controls[1] = 0.0;
        assert!(skipped != looker.sees_all(), "the streak shows");
    }
}

// The bake reads a map of another size under each texel's middle. A texel
// drawn from another place would show through a tile the bake called solid.
#[test]
fn a_map_of_any_size_on_a_ring_is_read_where_the_skip_map_read_it() {
    for size in [[5, 3], [31, 16], [33, 7], [200, 90]] {
        let mut sky = fixtures::skyline();
        sky.paint("fall", size, |x, y| {
            if (x + y) % 3 == 0 {
                painted(x)
            } else {
                fixtures::CLEAR
            }
        });
        let mut looker = Looker::new(&sky);
        for control in [0.0, 0.6] {
            looker.controls[0] = control;
            looker.skipping = true;
            let skipped = looker.sees_all();
            looker.skipping = false;
            assert!(skipped == looker.sees_all(), "{size:?} at {control}");
        }
    }
}

#[test]
fn below_its_image_a_ring_goes_on_as_its_bottom_row() {
    let mut sky = fixtures::skyline();
    sky.paint("ring", [32, 16], |x, y| {
        [(x * 7) as u8, if y == 15 { 200 } else { 10 }, 0, 255]
    });
    let looker = Looker::new(&sky);
    for column in 0..32 {
        let foot = looker.sees(at_column(column, 32, 0.01));
        for up in [-0.05, -0.4, -3.0] {
            assert!(same(foot, looker.sees(at_column(column, 32, up))));
        }
    }
}

#[test]
fn a_ring_shifts_by_its_distance_and_stops_at_half_of_it() {
    let mut sky = fixtures::skyline();
    sky.paint("ring", [32, 16], |x, _| [(x * 8) as u8, 0, 0, 255]);
    sky.erase("ring_e");
    let mut looker = Looker::new(&sky);
    let anchor = looker.eye;
    let from_anchor: Vec<Vec3> = (0..32)
        .map(|column| looker.sees(at_column(column, 32, 0.0)))
        .collect();
    let column_ahead = |looker: &Looker, turned: f32| {
        let seen = looker.sees(look(turned, 0.0));
        from_anchor.iter().position(|&column| same(column, seen))
    };
    // A step right shows more of the right: from `aside` metres along it, on a
    // ring 50 m off, what is ahead stands asin(aside / 50) to the right.
    for aside in [0.0_f32, 5.0, 12.0, 20.0, 24.0] {
        looker.eye = anchor + right_of(0.0) * aside;
        let right = (aside / 50.0).asin().to_degrees() + 3.0;
        let expected = 16 + (right / 11.25) as usize;
        // Three degrees right of ahead, seen from the ring's middle.
        let point = bearing(-right) * 50.0 - right_of(0.0) * aside;
        let turned = -point.dot(right_of(0.0)).atan2(point.dot(bearing(0.0)));
        assert_eq!(column_ahead(&looker, turned.to_degrees()), Some(expected));
    }
    looker.eye = anchor + right_of(0.0) * 25.0;
    let halfway = looker.sees_all();
    for aside in [25.5, 60.0, 400.0] {
        looker.eye = anchor + right_of(0.0) * aside;
        assert!(looker.sees_all() == halfway, "it stops at half");
    }

    let layer = sky.layer(0).as_object_mut().expect("a layer");
    layer.remove("distance");
    let mut unplaced = Looker::new(&sky);
    let still = unplaced.sees_all();
    unplaced.eye += Vec3::new(300.0, 0.0, 90.0);
    assert!(
        unplaced.sees_all() == still,
        "with no distance it never shifts"
    );
}

#[test]
fn moving_the_whole_level_changes_no_colour() {
    let mut sky = fixtures::every_rule(40.0);
    sky.anchor = [0.0; 3];
    let mut here = Looker::new(&sky);
    sky.anchor = [512.0, -64.0, 2048.0];
    let mut there = Looker::new(&sky);
    // Whole numbers, so the sums far out round nothing.
    for looker in [&mut here, &mut there] {
        looker.eye += Vec3::new(9.0, 2.0, -14.0);
    }
    for (here, there) in here.sees_all().into_iter().zip(there.sees_all()) {
        assert!(same(here, there));
    }
}

#[test]
fn a_colour_in_a_direction_is_the_opening_skys_with_its_streak_dark() {
    let mut sky = fixtures::every_rule(0.0);
    sky.layer(2)["glow"]["control"]["start"] = json!(0.4);
    for layer in [1, 2] {
        sky.layer(layer)["visible"]["control"]["start"] = json!(0.7);
    }
    let mut looker = Looker::new(&sky);
    assert_eq!(looker.controls[CLOUDS], 0.7);
    looker.controls[STRIKE] = 0.0;
    for way in directions() {
        let baked = colour_in_direction(&looker.images, &looker.packed, &looker.level, 0, way);
        assert_eq!(baked, looker.sees(way), "along {way}");
    }
}

// What the reference reads is what the shader's fetches read, so a sky stored
// either way draws the same picture.
#[test]
fn a_raw_and_a_zstd_build_draw_from_the_same_bytes() {
    let sky = fixtures::every_rule(75.0);
    let [raw, zstd] = [BlockCodec::Raw, BlockCodec::Zstd].map(|codec| sky.built_with(codec));
    assert_ne!(raw.images, zstd.images, "stored apart");
    let (raw, zstd) = (PackedImages::read(&raw), PackedImages::read(&zstd));
    assert!(raw == zstd);
}
