// One control's budget, judged by a whole texel's light on packed frames, with every helper there at once.
// See: context/plans/in-progress/living-sky/index.md (Limits; Acceptance, Control)

use serde_json::Value;

use super::*;
use crate::sky::frame::SOFT;
use crate::sky::images::NO_IMAGE;
use crate::sky::test_fixtures::{control, driven as driven_by};
use crate::sky::test_light::{PaintedTexel, most_turns};

fn power() -> Value {
    control("power", 1.0)
}

fn streak(order: &str) -> Value {
    json!({ "bind": "streak", "control": power(), "order": order, "width": 0.2 })
}

fn blink(seconds: f32) -> Value {
    json!({ "bind": "blink", "seconds": seconds, "share": 0.5, "order": "life" })
}

/// The city alone, under a glow no control moves.
fn city(glow: Value, visible: Option<Value>) -> Authored {
    let mut sky = every_rule(0.0);
    sky.keep_only(4);
    sky.sky["cityGlow"]["strength"] = json!(1);
    let layer = sky.layer(0).as_object_mut().expect("a layer");
    layer.insert("glow".to_owned(), glow);
    layer.remove("visible");
    if let Some(visible) = visible {
        layer.insert("visible".to_owned(), visible);
    }
    sky
}

/// Cloud a streak crosses, and lights, as the same control clears it.
fn cloud(transition: &str) -> Authored {
    let mut sky = every_rule(0.0);
    sky.keep_only(2);
    sky.sky["cityGlow"]["strength"] = json!(1);
    sky.layer(0)["glow"]["control"] = power();
    sky.layer(0)["visible"]["control"] = power();
    sky.layer(0)["visible"]["transition"] = json!(transition);
    sky
}

/// Every way of throwing the control about: `set`, `play`, and both by turns.
fn throws() -> Vec<Shape> {
    let mut throws = shapes();
    for ticks in [1, 4, 15] {
        for toggled in [false, true] {
            throws.push((
                format!("played every {ticks} ticks, toggled: {toggled}"),
                Box::new(move |time| {
                    let call = (time * 60.0 + 0.01) as u32 / ticks;
                    if toggled && call % 2 == 1 {
                        return asked(1.0, call);
                    }
                    played(call, 0.4, (call * ticks) as f32 / 60.0, time)
                }),
            ));
        }
    }
    throws
}

/// The most turns any texel's light takes within a second, on any layer. A
/// texel has every helper there is on it.
fn worst_texel(peer: &Peer) -> u32 {
    const PLACES: [u8; 4] = [0, 90, 180, ORDER_LAST];
    let mut worst = 0;
    for (at, plan) in peer.packed.plans[0].layers.iter().enumerate() {
        let helpers = plan.helpers.len();
        let is_soft = plan.record.has(SOFT);
        for painted in 0..PLACES.len().pow(helpers as u32) {
            let digit = |at: usize| painted / PLACES.len().pow(at as u32) % PLACES.len();
            let orders = (0..helpers).map(|at| PLACES[digit(at)]);
            let texel = PaintedTexel {
                orders: orders.collect(),
                alpha: if is_soft { 128 } else { 255 },
                glows: plan.record.helpers[1] > 0 || plan.record.first[2] != NO_IMAGE,
            };
            worst = worst.max(most_turns(&peer.frames, peer.rate, at, &texel));
        }
    }
    worst
}

/// Throws `sky`'s one control about, and holds each texel to three flashes a
/// second. With the limiter off it must pass three, or it proves nothing.
fn assert_three_flashes_at_most(name: &str, sky: &Authored) {
    let section = sky.level();
    let mut fastest_asked = 0;
    for rate in RATES {
        for (shape_name, shape) in throws() {
            let mut peer = Peer::of(&section, rate);
            peer.run(4.0, 0, &shape);
            let worst = worst_texel(&peer);
            assert!(worst <= 6, "{name}, {shape_name} at {rate}: {worst}");

            let mut free = Peer::of(&section, rate);
            free.limiting = false;
            free.run(1.0, 0, &shape);
            fastest_asked = fastest_asked.max(worst_texel(&free));
        }
    }
    assert!(fastest_asked > 6, "{name}: {fastest_asked}");
}

#[test]
fn a_streak_and_a_driven_helper_on_one_texel_flash_it_three_times_at_most() {
    for transition in ["stutter", "fade", "cut"] {
        let helper = |order| driven_by(power(), transition, Some(order));
        let glow = json!([helper("blackout"), streak("life")]);
        assert_three_flashes_at_most(&format!("glow, {transition}"), &city(glow, None));
        let over = city(streak("life"), Some(helper("fall")));
        assert_three_flashes_at_most(&format!("visible, {transition}"), &over);
        assert_three_flashes_at_most(&format!("cloud, {transition}"), &cloud(transition));
    }
    // Cloud lit by a city glow the control moves, which is smooth.
    let mut sky = cloud("cut");
    sky.sky["cityGlow"]["strength"] = json!({
        "bind": "drivenNumber", "control": power(), "from": 0.14, "to": 1,
    });
    let layer = sky.layer(0).as_object_mut().expect("a layer");
    layer.remove("visible");
    assert_three_flashes_at_most("lit cloud", &sky);
}

#[test]
fn a_control_on_glow_on_visible_and_on_the_citys_glow_flashes_three_times_at_most() {
    let glow = |transition| driven_by(power(), transition, Some("blackout"));
    let visible = |transition| driven_by(power(), transition, Some("fall"));
    let ends = |from: f32, to: f32| json!({ "bind": "drivenNumber", "control": power(), "from": from, "to": to });
    for transition in ["stutter", "fade", "cut"] {
        let mut sky = city(glow(transition), Some(visible("cut")));
        assert_three_flashes_at_most(&format!("both, {transition}"), &sky);
        sky.sky["cityGlow"]["strength"] = ends(0.14, 1.0);
        assert_three_flashes_at_most(&format!("all three, {transition}"), &sky);
        // The city's glow rises as its windows go out.
        let mut sky = city(glow(transition), None);
        sky.sky["cityGlow"]["strength"] = ends(1.0, 0.14);
        assert_three_flashes_at_most(&format!("against the glow, {transition}"), &sky);
    }
}

#[test]
fn a_blink_at_its_floor_leaves_a_control_less_to_flash_with() {
    for transition in ["stutter", "fade", "cut"] {
        let glow = json!([driven_by(power(), transition, Some("blackout")), blink(0.5)]);
        let sky = city(glow, None);
        assert_three_flashes_at_most(&format!("blink, {transition}"), &sky);

        // It blinks on, and the control still lands.
        let mut peer = Peer::new(&sky, 60);
        peer.run(1.0, 0, blackout(0.5));
        assert_eq!(peer.drawn.values, [0.0]);
        let blink = peer.helpers(BLINK)[0];
        assert!(
            peer.frames
                .iter()
                .any(|frame| frame.helpers[blink].shift.w > 0.0)
        );
        assert_eq!(peer.helpers(STUTTER), Vec::<usize>::new());
    }
}

// Four switches of a blink, and a streak with the value's way there and back, are too many.
#[test]
fn a_blink_holds_still_only_where_a_control_would_have_no_room_beside_it() {
    let cut = driven_by(power(), "cut", Some("fall"));
    let sky = city(json!([streak("life"), blink(0.5)]), Some(cut));
    assert_three_flashes_at_most("streak and blink", &sky);
    for limiting in [true, false] {
        let mut peer = Peer::new(&sky, 60);
        peer.limiting = limiting;
        peer.run(1.0, 0, |_| STANDING);
        let blink = peer.helpers(BLINK)[0];
        let loops = peer
            .frames
            .iter()
            .any(|frame| frame.helpers[blink].shift.w > 0.0);
        assert_eq!(loops, !limiting);
    }
}

#[test]
fn a_lone_play_draws_its_streak_beside_what_else_the_control_drives() {
    let over = city(
        streak("life"),
        Some(driven_by(power(), "stutter", Some("fall"))),
    );
    for sky in [cloud("cut"), over] {
        for rate in RATES {
            let mut peer = Peer::new(&sky, rate);
            peer.run(2.0, 0, |time| match time {
                ..0.1 => asked(0.0, 0),
                _ => played(1, 0.4, 0.1, time),
            });
            let lit = streaks(&peer).iter().filter(|&&(at, _)| at > 0.0).count();
            let seconds = lit as f32 / rate as f32;
            assert!(
                (seconds - 0.4).abs() <= 2.5 / rate as f32,
                "{seconds} s at {rate}"
            );
            assert_eq!(peer.drawn.values, [0.0], "and the value is back");
            // Its light would be a second flash on the cloud it crosses.
            assert!(
                peer.frames
                    .iter()
                    .all(|frame| frame.layers[0].streak.x == 0.0)
            );
        }
    }
}

// When the budget runs short the streak goes without, and the value lands.
#[test]
fn the_value_lands_soon_after_the_streaks_that_held_it() {
    for rate in RATES {
        for ticks in [1, 4, 15] {
            let mut peer = Peer::new(&cloud("cut"), rate);
            let last = 2.0;
            peer.run(last + 1.4, 0, |time| {
                if time >= last {
                    return asked(1.0, 1000);
                }
                let call = (time * 60.0 + 0.01) as u32 / ticks;
                played(call, 0.4, (call * ticks) as f32 / 60.0, time)
            });
            assert_eq!(peer.drawn.values, [1.0], "every {ticks} ticks at {rate}");
        }
        let mut peer = Peer::new(&cloud("cut"), rate);
        peer.run(6.1, 0, blackout(6.0));
        assert_eq!(peer.drawn.values, [0.0], "a slow set is never held");
        assert!(streaks(&peer).iter().any(|&(at, _)| at > 0.0));
    }
}

#[test]
fn a_streak_with_no_room_beside_its_controls_other_work_is_never_drawn() {
    let helper = |order| driven_by(power(), "cut", Some(order));
    let glow = json!([helper("blackout"), streak("life")]);
    let sky = city(glow, Some(helper("fall")));
    assert_three_flashes_at_most("glow, streak and visible", &sky);
    let mut peer = Peer::new(&sky, 60);
    peer.run(1.0, 0, |time| played(1, 0.8, 0.0, time));
    assert!(streaks(&peer).iter().all(|&(at, _)| at < 0.0));

    // Nor carried in from a level that drew it.
    let mut peer = Peer::new(&cloud("cut"), 60);
    let half = asked(0.5, 1);
    peer.run(1.5, 0, |_| half);
    assert_eq!(peer.drawn.streaks, [0.5]);
    peer.clamp = SkyControlClamp::for_level(&sky.level()).carrying(&peer.clamp, &[Some(0)]);
    peer.draw(&[half]);
    assert_eq!(peer.drawn.streaks, [0.0]);
}

/// Cloud with nothing on it but a streak, which lights it.
fn lightning() -> Authored {
    let mut sky = cloud("cut");
    sky.layer(0)
        .as_object_mut()
        .expect("a layer")
        .remove("visible");
    sky
}

#[test]
fn streaks_in_a_burst_flash_the_cloud_they_cross_three_times_at_most() {
    assert_three_flashes_at_most("lightning", &lightning());
    // Beside other work of the control, on a layer the streak never touches.
    let mut sky = every_rule(0.0);
    let city = sky.layer(4).clone();
    let deck = lightning().layer(0).clone();
    sky.sky["layers"] = json!([deck, city]);
    sky.sky["cityGlow"]["strength"] = json!(1);
    sky.layer(1)
        .as_object_mut()
        .expect("a layer")
        .remove("visible");
    sky.layer(1)["glow"] = driven_by(power(), "cut", Some("blackout"));
    assert_three_flashes_at_most("lightning over a city", &sky);
}

// A burst's later streaks go without, and the next lone one has it again.
#[test]
fn a_lone_streak_lights_its_cloud_as_script_asks() {
    for rate in RATES {
        let peers = [true, false].map(|limiting| {
            let mut peer = Peer::new(&lightning(), rate);
            peer.limiting = limiting;
            peer.run(6.0, 0, |time| match time {
                ..0.1 => asked(0.0, 0),
                ..2.0 => played(1, 0.4, 0.1, time),
                ..2.2 => played(2, 0.4, 2.0, time),
                ..4.0 => played(3, 0.4, 2.2, time),
                _ => played(4, 0.4, 4.0, time),
            });
            let light = |frame: &SkyFrame| frame.layers[0].streak.x;
            peer.frames.iter().map(light).collect::<Vec<f32>>()
        });
        let frame = |time: f32| (time * rate as f32) as usize;
        let second = |from: f32| frame(from)..frame(from + 0.9);
        let [limited, free] = &peers;
        for lone in [0.0, 3.9] {
            let (limited, free) = (&limited[second(lone)], &free[second(lone)]);
            assert!(free.iter().any(|&light| light > 0.0));
            let off = limited
                .iter()
                .zip(free)
                .filter(|(a, b)| (**a - **b).abs() > 1.0e-3);
            assert!(
                off.count() <= 2,
                "rounding alone may move a frame, at {rate}"
            );
        }
        assert!(limited[second(2.3)].iter().all(|&light| light == 0.0));
        assert!(free[second(2.3)].iter().any(|&light| light > 0.0));
    }
}

/// Soft cloud that glows, and that the control clears.
fn glowing_cloud(transition: &str, glow: Option<Value>) -> Authored {
    let mut sky = every_rule(0.0);
    sky.keep_only(5);
    sky.sky["cityGlow"]["strength"] = json!(1);
    sky.paint("puff_e", [32, 32], |_, _| [120, 90, 60, 255]);
    let layer = sky.layer(0).as_object_mut().expect("a layer");
    layer.insert(
        "visible".to_owned(),
        driven_by(power(), transition, Some("rise")),
    );
    if let Some(glow) = glow {
        layer.insert("glow".to_owned(), glow);
    }
    sky
}

// Thinning, its paint is gone before its glow is, which is two turns a pass.
#[test]
fn soft_cloud_with_a_glow_image_flashes_three_times_at_most_as_it_goes() {
    for transition in ["stutter", "fade", "cut"] {
        for blinks in [None, Some(40.0), Some(3.0), Some(0.5)] {
            let sky = glowing_cloud(transition, blinks.map(blink));
            assert_three_flashes_at_most(&format!("{transition}, blinks {blinks:?}"), &sky);
        }
        // A quick blink runs on, and beside it the cloud leaves whole.
        let mut peer = Peer::new(&glowing_cloud(transition, Some(blink(0.5))), 60);
        peer.run(1.0, 0, |_| STANDING);
        assert!(peer.packed.plans[0].layers[0].record.has(SOFT));
        assert!(!peer.frames[0].layers[0].has(SOFT));
        let blink = peer.helpers(BLINK)[0];
        assert!(
            peer.frames
                .iter()
                .any(|frame| frame.helpers[blink].shift.w > 0.0)
        );
    }
}

#[test]
fn a_quick_blink_costs_the_stutter_on_its_own_layer_alone() {
    let mut sky = every_rule(0.0);
    let mut signs = sky.layer(4).clone();
    signs["glow"][1]["seconds"] = json!(3);
    sky.sky["layers"] = json!([sky.layer(4).clone(), signs]);
    assert_three_flashes_at_most("city and signs", &sky);
    let mut peer = Peer::new(&sky, 60);
    peer.run(6.5, POWER, blackout(6.0));
    let [city, signs] = [0, 1].map(|layer| peer.frames[0].layers[layer].helpers[0] as usize);
    assert_eq!(peer.helpers(STUTTER), [city]);
    for order in (0..=ORDER_LAST).step_by(9) {
        assert_eq!(relit(&peer.history(city, order)), 2, "{order}");
        assert_eq!(relit(&peer.history(signs, order)), 0, "{order}");
    }
}
