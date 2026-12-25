// Headless tests for an outline's width: what it says on every side of a
// letter, at both of its mask's resolutions and under any blur.
//
// Positions, sizes and shadow lengths are device pixels.
//
// See: context/lib/ui.md §5

use postretro_ui::text::{FaceRequest, UI_MONO_FONT_FAMILY};
use postretro_ui::{UiText, UiTextShadow};

use crate::render::gpu_test_harness::{Readback, gpu_or_skip};
use crate::render::ui::text_test_fixtures::{
    BLACK, Rig, SHADOW, WHITE, assert_close, over, pixels, shade, styled, text,
};

/// A line of pixels in px of solid shadow. A white letter hides the shadow
/// under it, by as much as it covers of a pixel.
fn solid(line: impl Iterator<Item = [u8; 4]>) -> f64 {
    line.map(shade).sum::<f64>() / f64::from(SHADOW.color[3])
}

fn outline_alone(outline: f32) -> UiTextShadow {
    UiTextShadow {
        outline,
        blur: 0.0,
        strength: 0.0,
        ..SHADOW
    }
}

/// The blur never touches the outline channel; strength 0 shows that
/// channel alone.
#[test]
fn a_thin_outline_keeps_its_width_and_darkness_under_any_blur() {
    let test = "a_thin_outline_keeps_its_width_and_darkness_under_any_blur";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(ctx);
    for size in [18.0, 24.0, 40.0] {
        for quarter in 0..4 {
            let x = 100.0 + quarter as f32 / 4.0;
            let mut draw = |blur, strength| {
                let shadow = UiTextShadow {
                    blur,
                    strength,
                    ..SHADOW
                };
                let letter = styled(text("I", [x, 70.0], size), shadow);
                rig.frame(&[over(WHITE, [letter])]).pixels
            };
            let alone = draw(0.0, 0.0);
            let row = 70 + (size * 0.6) as u32;
            // Both sides of the stem.
            let width = |rb: &Readback| solid((0..rb.width).map(|x| rb.at(x, row))) / 2.0;
            let darkest = |rb: &Readback| {
                let across = (0..rb.width).map(|x| shade(rb.at(x, row)));
                across.fold(0.0, f64::max)
            };
            let what = format!("{size} px at {x}");
            let one_px = width(&alone);
            assert!((0.85..=1.25).contains(&one_px), "{what}: {one_px:.2} px");
            let dark = darkest(&alone);
            assert!(dark > 0.55, "{what}: {dark:.2}");
            for blur in [4.0, 32.0] {
                assert_close(&draw(blur, 0.0), &alone, 1, &what);
                let whole = darkest(&draw(blur, SHADOW.strength));
                assert!(
                    (whole - dark).abs() < 0.02,
                    "{what}, blur {blur}: {whole:.2}"
                );
            }
        }
    }
}

/// No hinting moves this font's edges onto whole pixels, so most sizes leave a
/// letter's top row, and a dash's bottom row, covered in part.
#[test]
fn an_outline_is_as_wide_above_and_below_a_letter_as_beside_it() {
    let test = "an_outline_is_as_wide_above_and_below_a_letter_as_beside_it";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(ctx);
    // The last is wide enough to build at half resolution.
    for (outline, tolerance) in [(3.0, 0.06), (8.0, 0.06), (24.0, 0.45)] {
        let shadow = outline_alone(outline);
        let (mut faint_tops, mut faint_bottoms) = (0, 0);
        for step in 0..24 {
            let size = 40.0 + 0.7 * step as f32;
            for content in ["H", "E", "-"] {
                let face = FaceRequest::regular(UI_MONO_FONT_FAMILY);
                let mut letter = UiText::new(content, [90.0, 80.0], size, BLACK, face);
                let ink = rig.frame(&[over(WHITE, [letter.clone()])]).pixels;
                letter.color = [255; 4];
                let cast = rig.frame(&[over(WHITE, [styled(letter, shadow)])]).pixels;

                // Down through the left stem, and across its middle.
                let inked = |x: u32, y: u32| shade(ink.at(x, y));
                let height = |x: u32| (0..ink.height).map(|y| inked(x, y)).sum::<f64>();
                let tallest = (0..ink.width).map(height).fold(0.0, f64::max);
                let stem = (0..ink.width)
                    .find(|&x| height(x) > tallest - 0.01)
                    .expect("a letter has a stem");
                let mut rows = (0..ink.height).filter(|&y| inked(stem, y) > 0.0);
                let top = rows.next().expect("a stem has ink");
                let bottom = rows.next_back().expect("a stem has a second row");
                faint_tops += usize::from(inked(stem, top) < 0.3);
                faint_bottoms += usize::from(inked(stem, bottom) < 0.3);

                let middle = u32::midpoint(top, bottom);
                let widths = [
                    solid((0..middle).map(|y| cast.at(stem, y))),
                    solid((middle..cast.height).map(|y| cast.at(stem, y))),
                    solid((0..stem).map(|x| cast.at(x, middle))),
                ];
                for (side, width) in ["above", "below", "beside"].into_iter().zip(widths) {
                    assert!(
                        (width - f64::from(outline)).abs() <= tolerance,
                        "{content} at {size} px, outline {outline}: {width:.2} px {side}"
                    );
                }
            }
        }
        assert!(
            faint_tops > 5 && faint_bottoms > 2,
            "{faint_tops}, {faint_bottoms}"
        );
    }
}

/// A stem whose sides cover their columns in part, at the corners above all.
#[test]
fn an_outline_reaches_its_width_from_every_solid_pixel() {
    let test = "an_outline_reaches_its_width_from_every_solid_pixel";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    const OUTLINE: f64 = 8.0;
    let mut rig = Rig::new(ctx);
    let mut faint_sides = 0;
    for step in 0..12 {
        let size = 40.0 + 0.7 * step as f32;
        let mut letter = text("I", [90.0, 80.0], size);
        letter.color = BLACK;
        let ink = rig.frame(&[over(WHITE, [letter.clone()])]).pixels;
        letter.color = [255; 4];
        let shadow = outline_alone(OUTLINE as f32);
        let cast = rig.frame(&[over(WHITE, [styled(letter, shadow)])]).pixels;
        let edge = |(_, _, p): &(u32, u32, [u8; 4])| (0.02..0.3).contains(&shade(*p));
        faint_sides += usize::from(pixels(&ink).any(|p| edge(&p)));

        let solids: Vec<(u32, u32)> = pixels(&ink)
            .filter(|(_, _, p)| *p == BLACK)
            .map(|(x, y, _)| (x, y))
            .collect();
        for (x, y, pixel) in pixels(&cast).filter(|&(x, y, _)| ink.at(x, y)[0] == 255) {
            let apart = |&(sx, sy): &(u32, u32)| {
                (f64::from(x) - f64::from(sx)).hypot(f64::from(y) - f64::from(sy))
            };
            let nearest = solids.iter().map(apart).fold(f64::MAX, f64::min);
            let least = (OUTLINE + 1.0 - nearest).clamp(0.0, 1.0);
            let shown = solid([pixel].into_iter());
            assert!(
                shown >= least - 0.06,
                "{size} px at ({x}, {y}): {shown:.2} of {least:.2}"
            );
        }
    }
    assert!(faint_sides >= 3, "{faint_sides} faint sides");
}
