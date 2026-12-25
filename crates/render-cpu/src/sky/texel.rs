// The rules that decide one sky texel: order, transitions, streaks, blinks and stepped tones.
// See: context/plans/in-progress/living-sky-contract.md (Conventions)
//      context/plans/in-progress/living-sky/ip-check.md (Rules S4, S9)

//! Mirrored by `shaders/sky.wgsl`, name for name. Every rule takes a texel's
//! painted place and a control, and nothing else about where the texel is.

use glam::Vec3;

use super::description::Transition;

/// An order map's value for a texel its effect does not touch.
pub const OUTSIDE: u8 = 255;
/// The last painted value. Beyond an overhead map's span, and with no map, a
/// texel reads as this.
pub const LAST: u8 = 254;
/// The stretch of a control's travel a transition takes past a texel's place.
pub const STRETCH: f32 = 1.0 / 12.0;
/// How far apart light tones are, on a gamma 2 scale from 0 to 1.
const TONES: f32 = 11.0;

/// A texel's painted place, from 0 (first) to 1 (last).
pub fn place(order: u8) -> f32 {
    f32::from(order) / f32::from(LAST)
}

/// What a control has gone past, for [`progress`]. The ends are set clear of
/// every place, so no rounding leaves a texel on at 0 or off at 1.
pub fn travel(control: f32) -> f32 {
    if control <= 0.0 {
        2.0
    } else if control >= 1.0 {
        -1.0
    } else {
        1.0 - control
    }
}

/// How far into its transition a texel is: 0 or less before its place, 1 or
/// more once finished.
pub fn progress(travel: f32, place: f32) -> f32 {
    (travel - place * (1.0 - STRETCH)) / STRETCH
}

/// How much of a texel `drivenBy` leaves at `progress`, 1 to 0. The stutter's
/// two relightings are fixed stretches of the control's travel past the place.
pub fn driven(progress: f32, transition: Transition) -> f32 {
    if progress <= 0.0 {
        return 1.0;
    }
    match transition {
        Transition::Cut => 0.0,
        Transition::Fade => (1.0 - progress).max(0.0),
        Transition::Stutter => {
            let on = progress < 0.16
                || (progress > 0.34 && progress < 0.52)
                || (progress > 0.80 && progress < 0.90);
            f32::from(u8::from(on))
        }
    }
}

/// Whether a streak `width` wide is on a texel. `control` is
/// [`streak_control`]'s.
pub fn streaked(control: f32, place: f32, width: f32) -> bool {
    let start = place * (1.0 - width);
    control > start && control < start + width
}

/// A streak's control, out of every texel's reach while it rests at an end.
pub fn streak_control(control: f32) -> f32 {
    if control <= 0.0 || control >= 1.0 {
        -1.0
    } else {
        control
    }
}

/// Whether a blinking texel is on: for `share` of each loop, from its place.
pub fn blinks_on(phase: f32, place: f32, share: f32) -> bool {
    let past = phase - place;
    past - past.floor() < share
}

/// `light` moved to the nearest of the stepped tones, hue kept.
pub fn stepped(light: Vec3) -> Vec3 {
    let peak = light.max_element().max(1.0e-4);
    let tone = ((peak.sqrt() * TONES).floor() + 0.5) / TONES;
    light * (tone * tone / peak)
}

/// `at` pulled to the middle of its texel except across a pixel's `width` of
/// the seam: texels stay flat and their edges stay antialiased.
pub fn reconstruct(at: f32, width: f32) -> f32 {
    let seam = (at + 0.5).floor();
    seam + ((at - seam) / width.max(1.0e-6)).clamp(-0.5, 0.5)
}

/// `value` brought into `0..size`, whichever side it lies.
pub fn wrapped(value: i32, size: i32) -> i32 {
    value.rem_euclid(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Transition; 3] = [Transition::Stutter, Transition::Fade, Transition::Cut];

    #[test]
    fn driven_texel_is_whole_at_one_and_gone_at_zero_whatever_its_place() {
        for transition in ALL {
            for order in 0..=LAST {
                let at = |control| driven(progress(travel(control), place(order)), transition);
                assert!((at(1.0) - 1.0).abs() < f32::EPSILON, "{order}");
                assert!(at(0.0).abs() < f32::EPSILON, "{order}");
            }
        }
    }

    #[test]
    fn cut_leaves_exactly_the_texels_the_order_has_not_reached() {
        for control in [0.1, 0.35, 0.5, 0.92] {
            for order in 0..=LAST {
                let on = driven(progress(travel(control), place(order)), Transition::Cut) > 0.5;
                let reached = 1.0 - control > place(order) * (1.0 - STRETCH);
                assert_eq!(on, !reached, "control {control} order {order}");
            }
        }
    }

    #[test]
    fn stutter_relights_twice_past_its_place_then_stays_off() {
        for order in [0, 90, LAST] {
            let states: Vec<bool> = (0..=4000)
                .map(|step| {
                    let past = -0.01 + step as f32 / 4000.0 * (STRETCH + 0.02);
                    let travel = place(order) * (1.0 - STRETCH) + past;
                    driven(progress(travel, place(order)), Transition::Stutter) > 0.5
                })
                .collect();
            let relit = states.windows(2).filter(|pair| !pair[0] && pair[1]).count();
            assert_eq!(relit, 2, "order {order}");
            assert!(states[0] && !states[4000], "order {order}");
        }
    }

    #[test]
    fn streak_shows_nothing_at_rest_and_crosses_every_place_between() {
        for order in 0..=LAST {
            for rest in [0.0, 1.0] {
                assert!(!streaked(streak_control(rest), place(order), 0.1));
            }
            assert!((1..1000).any(|step| streaked(
                streak_control(step as f32 / 1000.0),
                place(order),
                0.1
            )));
        }
    }

    #[test]
    fn blink_is_on_for_its_share_of_a_loop_from_its_place() {
        assert!(blinks_on(0.30, 0.30, 0.8));
        assert!(
            blinks_on(0.05, 0.30, 0.8),
            "the share wraps past the loop's end"
        );
        assert!(!blinks_on(0.15, 0.30, 0.8));
        let on = (0..1000)
            .filter(|step| blinks_on(*step as f32 / 1000.0, 0.62, 0.8))
            .count();
        assert!((799..=801).contains(&on));
    }

    #[test]
    fn stepped_light_takes_few_tones_and_keeps_its_hue() {
        let hue = Vec3::new(1.0, 0.5, 0.25);
        let mut tones: Vec<u32> = (1..2000)
            .map(|step| stepped(hue * step as f32 / 2000.0).x.to_bits())
            .collect();
        tones.dedup();
        // Rounding splits a tone into neighbours a bit apart; count the steps.
        tones.dedup_by(|a, b| (f32::from_bits(*a) - f32::from_bits(*b)).abs() < 1.0e-4);
        assert_eq!(tones.len(), 11);
        let lit = stepped(hue * 0.4);
        assert!((lit.y / lit.x - 0.5).abs() < 1.0e-5 && (lit.z / lit.x - 0.25).abs() < 1.0e-5);
    }

    #[test]
    fn reconstruction_is_flat_inside_a_texel_and_crosses_the_seam_in_one_width() {
        assert!((reconstruct(3.3, 0.1) - 3.5).abs() < 1.0e-6);
        assert!((reconstruct(3.8, 0.1) - 3.5).abs() < 1.0e-6);
        assert!((reconstruct(4.0, 0.1) - 4.0).abs() < 1.0e-6);
        assert!((reconstruct(4.06, 0.1) - 4.5).abs() < 1.0e-6);
    }
}
