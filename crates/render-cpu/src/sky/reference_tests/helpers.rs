// Which texels each helper leaves on, texel by texel, on a ring whose picture is one flat colour.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, Texels)

use serde_json::{Value, json};

use super::fixtures::{CLEAR, control, driven};
use super::*;

const SIZE: [u32; 2] = [32, 16];
/// High enough on the ring to miss its bottom row, and low enough to hit it.
const UP: f32 = 1.0;

/// A black ring that glows white wherever its helpers let it.
fn ring(property: &str, helpers: Value) -> Authored {
    let mut sky = fixtures::skyline();
    let layer = sky.layer(0).as_object_mut().expect("a layer");
    layer.remove("visible");
    layer.insert(property.to_owned(), helpers);
    sky.paint("ring", SIZE, |_, _| [0, 0, 0, 255]);
    sky.paint("ring_e", SIZE, |_, _| [255; 4]);
    sky
}

/// The columns of the ring that show their glow, in a world whose backdrop no
/// texel matches.
fn lit(looker: &Looker) -> Vec<bool> {
    let frame = looker.frame();
    (0..SIZE[0])
        .map(|column| {
            let way = at_column(column, SIZE[0], UP);
            same(looker.shade(&frame, &toward(way)), Vec3::ONE)
        })
        .collect()
}

fn power() -> Value {
    control("power", 1.0)
}

/// Column 0 first, then a step of 8 a column.
fn ramp(x: u32, _: u32) -> [u8; 4] {
    painted(x * 8)
}

#[test]
fn a_cut_leaves_exactly_the_texels_its_painted_order_has_not_reached() {
    for property in ["glow", "visible"] {
        let mut sky = ring(property, driven(power(), "cut", Some("ramp")));
        sky.paint("ramp", SIZE, ramp);
        let mut looker = Looker::new(&sky);
        for step in 0..=40 {
            let control = step as f32 / 40.0;
            looker.controls[0] = control;
            let expected: Vec<bool> = (0..32)
                .map(|column| match step {
                    0 => false,
                    40 => true,
                    _ => 1.0 - control <= (column * 8) as f32 / 254.0 * 11.0 / 12.0,
                })
                .collect();
            assert_eq!(lit(&looker), expected, "{property} at {control}");
        }
    }
}

/// Steps from a control at 1 to one at 0, many to a texel's transition.
const STEPS: i32 = 1200;

/// Whether `way` shows its glow whole at each of `steps` down from 1.
fn history(looker: &mut Looker, way: Vec3, steps: impl Iterator<Item = i32>) -> Vec<bool> {
    steps
        .map(|step| {
            looker.controls[0] = 1.0 - step as f32 / STEPS as f32;
            same(looker.sees(way), Vec3::ONE)
        })
        .collect()
}

#[test]
fn a_stutter_relights_a_texel_twice_and_runs_in_reverse_on_the_way_back() {
    let mut sky = ring("glow", driven(power(), "stutter", Some("ramp")));
    sky.paint("ramp", SIZE, ramp);
    let mut looker = Looker::new(&sky);
    for column in [0, 13, 31] {
        let way = at_column(column, SIZE[0], UP);
        let down = history(&mut looker, way, 0..=STEPS);
        let relit = down.windows(2).filter(|pair| !pair[0] && pair[1]).count();
        assert_eq!(relit, 2, "column {column}");
        assert_eq!([down[0], down[STEPS as usize]], [true, false]);
        // The same steps again, from 0 back up: no state is kept between them.
        let mut up = history(&mut looker, way, (0..=STEPS).rev());
        up.reverse();
        assert!(up == down, "column {column}");
    }
}

#[test]
fn a_patch_painted_elsewhere_switches_at_the_same_moments() {
    let histories = [[4, 2], [21, 9]].map(|[left, top]| {
        let mut sky = ring("glow", driven(power(), "stutter", Some("patch")));
        sky.paint("patch", SIZE, |x, y| {
            let inside = (left..left + 6).contains(&x) && (top..top + 6).contains(&y);
            if inside { painted(90) } else { painted(200) }
        });
        let mut looker = Looker::new(&sky);
        // The middle of the patch, whichever row that is.
        let rows = SIZE[0] as f32 / std::f32::consts::TAU;
        let up = (SIZE[1] as f32 - top as f32 - 3.5) / rows;
        history(&mut looker, at_column(left + 3, SIZE[0], up), 0..=STEPS)
    });
    assert!(histories[0] == histories[1]);
    assert!(histories[0].contains(&false) && histories[0][0]);
}

// Two pictures of other sizes, one order: whatever paints a value, it switches
// on one step of the control.
#[test]
fn texels_painted_alike_in_every_map_change_on_one_step() {
    for transition in ["cut", "stutter", "fade"] {
        let histories = [[32, 16], [7, 5], [90, 40]].map(|size| {
            let mut sky = ring("glow", driven(power(), transition, Some("patch")));
            sky.paint("patch", size, |x, _| {
                painted(if x < size[0] / 2 { 77 } else { 190 })
            });
            let mut looker = Looker::new(&sky);
            [3, 28].map(|column| history(&mut looker, at_column(column, SIZE[0], UP), 0..=STEPS))
        });
        assert!(histories.iter().all(|history| *history == histories[0]));
        assert_ne!(histories[0][0], histories[0][1]);
    }
}

#[test]
fn a_clear_texel_stays_on_under_every_rule_but_the_streaks() {
    let half = |x: u32, y: u32| if x < 16 { CLEAR } else { painted(y * 9) };
    let streak = json!({ "bind": "streak", "control": power(), "width": 0.5, "order": "half" });
    let blink = json!({ "bind": "blink", "seconds": 10, "order": "half" });
    for (helper, stays) in [
        (driven(power(), "cut", Some("half")), true),
        (driven(power(), "stutter", Some("half")), true),
        (driven(power(), "fade", Some("half")), true),
        (blink, true),
        (streak, false),
    ] {
        let name = helper.to_string();
        let mut sky = ring("glow", helper);
        sky.paint("half", SIZE, half);
        let mut looker = Looker::new(&sky);
        let mut painted_states = [false; 2];
        for step in 0..=60 {
            // A blink has no control: the clock moves instead.
            if let Some(control) = looker.controls.first_mut() {
                *control = step as f32 / 60.0;
            }
            looker.at(f64::from(step) / 6.0);
            let lit = lit(&looker);
            assert_eq!(lit[..16], [stays; 16], "{name}, step {step}");
            painted_states[usize::from(lit[16])] = true;
        }
        assert_eq!(painted_states, [true; 2], "{name}: painted texels switch");
    }
}

#[test]
fn with_its_control_at_0_only_the_painted_building_is_gone() {
    let mut looker = Looker::new(&fixtures::skyline());
    looker.controls[0] = 0.0;
    for column in 0..32 {
        for up in [0.4, -0.4] {
            let way = at_column(column, 32, up);
            let gone = same(looker.sees(way), looker.backdrop(way));
            assert_eq!(gone, (8..16).contains(&column), "column {column}");
        }
    }
}

#[test]
fn a_texel_that_is_not_visible_shows_the_layer_behind_and_takes_its_glow_with_it() {
    let mut sky = ring("visible", driven(power(), "cut", None));
    let behind = json!({ "kind": "horizon", "image": "behind" });
    sky.paint("behind", SIZE, |x, _| [(x * 8) as u8, 90, 0, 255]);
    let front = sky.layer(0).clone();
    sky.sky["layers"] = json!([behind, front]);
    let mut looker = Looker::new(&sky);
    assert_eq!(lit(&looker), [true; 32]);
    looker.controls[0] = 0.0;
    let gone = looker.sees_all();
    sky.keep_only(0);
    assert_eq!(gone, Looker::new(&sky).sees_all());
}

#[test]
fn two_helpers_light_a_texel_only_where_both_do() {
    let halves = |x: u32, y: u32, first: bool| {
        let on = if first { x < 20 } else { x >= 10 };
        if on { CLEAR } else { painted(y) }
    };
    let one = driven(control("one", 0.0), "cut", Some("first"));
    let other = driven(control("other", 0.0), "stutter", Some("second"));
    let columns = |helpers: Value| {
        let mut sky = ring("glow", helpers);
        sky.paint("first", SIZE, |x, y| halves(x, y, true));
        sky.paint("second", SIZE, |x, y| halves(x, y, false));
        lit(&Looker::new(&sky))
    };
    let (first, second) = (columns(json!(one)), columns(json!(other)));
    let both: Vec<bool> = first.iter().zip(&second).map(|(a, b)| *a && *b).collect();
    assert_eq!(both.iter().filter(|&&on| on).count(), 10);
    assert_eq!(columns(json!([one, other])), both);
}

#[test]
fn emissive_scales_a_layers_glow_image_and_nothing_else() {
    let shows = |emissive: Option<f32>, glows: bool| {
        let mut sky = fixtures::skyline();
        sky.paint("ring", SIZE, |x, _| [(x * 8) as u8, 60, 20, 255]);
        sky.paint("ring_e", SIZE, |x, y| [(y * 9) as u8, x as u8, 40, 255]);
        if !glows {
            sky.paint("ring_e", SIZE, |_, _| [0, 0, 0, 255]);
        }
        if let Some(emissive) = emissive {
            sky.layer(0)["emissive"] = json!(emissive);
        }
        Looker::new(&sky).sees_all()
    };
    let (absent, dark) = (shows(None, true), shows(None, false));
    assert_eq!(shows(Some(1.0), true), absent);
    assert_eq!(shows(Some(0.0), true), dark, "the layer's colour alone");
    let bright = shows(Some(2.4), true);
    assert_ne!(absent, dark);
    for ((bright, absent), dark) in bright.iter().zip(&absent).zip(&dark) {
        let expected = *dark + (*absent - *dark) * 2.4;
        assert!(
            (*bright - expected).length() < 1.0e-5,
            "{bright} {expected}"
        );
    }
}

// Black on the left and white on the right. A rule that lights only places
// between them would show if any pixel read an order nobody painted.
#[test]
fn no_pixel_across_two_painted_texels_shows_a_place_between_them() {
    let streak = json!({ "bind": "streak", "control": power(), "width": 0.4, "order": "edge" });
    let mut sky = ring("glow", streak);
    sky.paint("edge", SIZE, |x, _| painted(if x < 16 { 0 } else { 254 }));
    let mut looker = Looker::new(&sky);
    looker.controls[0] = 0.5;
    let frame = looker.frame();
    for step in -200..=200 {
        let turned = step as f32 * 0.05;
        for wide in [0.0, 0.02, 0.2, 1.5] {
            let ray = Ray {
                way: look(turned, 0.6),
                right: right_of(turned) * wide,
                down: Vec3::NEG_Y * wide,
            };
            assert_eq!(looker.shade(&frame, &ray), Vec3::ZERO, "{turned} {wide}");
        }
    }
    // The rule does light a place between, where one is painted.
    sky.paint("edge", SIZE, |_, _| painted(127));
    let mut between = Looker::new(&sky);
    between.controls[0] = 0.5;
    assert_eq!(lit(&between), [true; 32]);
}

#[test]
fn a_blink_is_on_for_its_share_of_each_loop_from_its_painted_place() {
    for (share, expected) in [(None, 0.8), (Some(0.25), 0.25)] {
        let mut blink = json!({ "bind": "blink", "seconds": 20, "order": "ramp" });
        if let Some(share) = share {
            blink["share"] = json!(share);
        }
        let mut sky = ring("glow", blink);
        sky.paint("ramp", SIZE, ramp);
        let mut looker = Looker::new(&sky);
        let steps = 2000;
        let states: Vec<Vec<bool>> = (0..steps)
            .map(|step| lit(looker.at(f64::from(step) * 20.0 / f64::from(steps))))
            .collect();
        for column in [0, 9, 31] {
            let on = |step: i32| states[step.rem_euclid(steps) as usize][column];
            let whole = (0..steps).filter(|&step| on(step)).count() as f32 / steps as f32;
            assert!((whole - expected).abs() < 2.0e-3, "on for {whole}");
            let place = (column * 8) as f32 / 254.0 * steps as f32;
            assert!(
                on(place as i32 + 2) && !on(place as i32 - 2),
                "from {place}"
            );
        }
        // The next loop is the same loop.
        assert_eq!(lit(looker.at(47.0)), states[700]);
    }
}

#[test]
fn a_driven_light_is_at_from_with_its_control_at_0_and_at_to_with_it_at_1() {
    let lit_by = |strength: Value, control: f32| {
        let mut sky = fixtures::every_rule(20.0);
        // The clouds and the backdrop alone take the city's light.
        sky.keep_only(1);
        sky.sky["cityGlow"]["strength"] = strength;
        let mut looker = Looker::new(&sky);
        if let Some(at) = looker.level.control("power") {
            looker.controls[at] = control;
        }
        looker.sees_all()
    };
    let driven = json!({ "bind": "drivenNumber", "control": power(), "from": 0.14, "to": 1.7 });
    let [dark, whole] = [json!(0.14), json!(1.7)].map(|fixed| lit_by(fixed, 0.0));
    assert_ne!(dark, whole);
    for (control, fixed) in [(0.0, dark), (1.0, whole)] {
        let driven = lit_by(driven.clone(), control);
        assert!(driven.iter().zip(&fixed).all(|(a, b)| same(*a, *b)));
    }
}

#[test]
fn a_thin_texel_goes_before_a_thick_one_painted_alike() {
    let mut sky = fixtures::skyline();
    sky.paint("ring", SIZE, |x, _| {
        [255, 255, 255, if x < 16 { 60 } else { 250 }]
    });
    sky.paint("fall", SIZE, |_, _| painted(0));
    sky.erase("ring_e");
    let mut looker = Looker::new(&sky);
    let hidden = |looker: &Looker, turned| {
        let way = look(turned, 0.1);
        same(looker.sees(way), looker.backdrop(way))
    };
    // A third into the stretch: past the thin texels' alpha, short of the thick.
    looker.controls[0] = 1.0 - texel::STRETCH / 3.0;
    assert!(hidden(&looker, 90.0) && !hidden(&looker, -90.0));
    looker.controls[0] = 0.0;
    assert!(hidden(&looker, 90.0) && hidden(&looker, -90.0));
}
