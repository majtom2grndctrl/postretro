// Headless pixel tests for every style a mod may author, at both ends of each
// field's range and through a fade.
//
// Positions, sizes and shadow lengths are device pixels; 4K draws three to a
// logical pixel.
//
// See: context/lib/ui.md §5

use std::path::Path;

use postretro_foundation::TextShadow;
use postretro_scripting_core::data_descriptors::FontFamilyFiles;
use postretro_ui::text::FaceRequest;
use postretro_ui::{UiText, UiTextShadow};

use super::build::MASK_WGSL;
use crate::render::gpu_test_harness::{Readback, gpu_or_skip};
use crate::render::ui::text_prepare_gate_test::{Frame, Item, Rig, layer, pinned_atlas_rig, text};
use crate::render::ui::text_shadow_test::{
    BLACK, SHADOW, WHITE, assert_close, over, pixels, shade, shadowed,
};
use crate::render::ui::tree::UiDrawData;

const SCALE_4K: f32 = 3.0;

fn styled(text: UiText, shadow: UiTextShadow) -> UiText {
    UiText {
        shadow: Some(shadow),
        ..text
    }
}

/// Every limit the validator sets, at 4K.
fn at_every_limit() -> UiTextShadow {
    UiTextShadow {
        outline: TextShadow::MAX_OUTLINE * SCALE_4K,
        blur: TextShadow::MAX_BLUR * SCALE_4K,
        offset: [TextShadow::MAX_OFFSET * SCALE_4K; 2],
        strength: TextShadow::MAX_STRENGTH,
        ..SHADOW
    }
}

/// `rig.frame`, with any device validation error failing the test by name.
fn valid_frame(rig: &mut Rig, layers: &[UiDrawData], what: &str) -> Frame {
    let scope = rig
        .ctx
        .device
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let frame = rig.frame(layers);
    let error = pollster::block_on(scope.pop());
    assert!(error.is_none(), "{what}: {error:?}");
    frame
}

/// AC 11. The offset is wide enough that the blur lands clear of the letter.
#[test]
fn offset_moves_the_blur_and_leaves_the_outline() {
    let Some(ctx) = gpu_or_skip("offset_moves_the_blur_and_leaves_the_outline") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let base = UiTextShadow {
        outline: 3.0,
        ..SHADOW
    };
    let mut draw = |shadow| {
        let letter = styled(text("I", [40.0, 30.0], 40.0), shadow);
        rig.frame(&[over(WHITE, [letter])]).pixels
    };
    let (right, down) = (60, 40);
    let moved = draw(UiTextShadow {
        offset: [right as f32, down as f32],
        ..base
    });
    let outline = draw(UiTextShadow {
        strength: 0.0,
        ..base
    });
    let blur = draw(UiTextShadow {
        outline: 0.0,
        ..base
    });
    let mut ink = text("I", [40.0, 30.0], 40.0);
    ink.color = BLACK;
    let ink = rig.frame(&[over(WHITE, [ink])]).pixels;
    let clear_of_blur = |x: u32| x < 80;
    let mut compared = [0; 2];
    for (x, y, pixel) in pixels(&moved) {
        if clear_of_blur(x) {
            assert_eq!(pixel, outline.at(x, y), "the outline at ({x}, {y})");
            compared[0] += usize::from(shade(pixel) > 0.1);
        } else if y >= down {
            let (x0, y0) = (x - right, y - down);
            let still = shade(blur.at(x0, y0));
            // The white letter hides its own blur where nothing moved it.
            if still > 0.0 && shade(ink.at(x0, y0)) == 0.0 {
                let apart = (shade(pixel) - still).abs();
                assert!(apart < 0.02, "the blur at ({x}, {y}) is {apart} off");
                compared[1] += 1;
            }
        }
    }
    assert!(compared.iter().all(|&n| n > 50), "{compared:?}");
}

/// AC 12. The darkest any fully inked pixel turns, against the same fade with
/// no shadow, as a share of white.
#[test]
fn a_fading_letter_keeps_its_color_over_its_shadow() {
    let Some(ctx) = gpu_or_skip("a_fading_letter_keeps_its_color_over_its_shadow") else {
        return;
    };
    const TOLERANCE: f64 = 0.08;
    let mut rig = Rig::new(ctx);
    for size in [24.0, 54.0] {
        for color in [[255, 255, 255], [255, 96, 32]] {
            let fading = |alpha, shadow| {
                let mut line = text("-42 HP", [16.0, 40.0], size);
                line.color = [color[0], color[1], color[2], alpha];
                line.shadow = shadow;
                line
            };
            let line = |alpha, shadow| [over(WHITE, [fading(alpha, shadow)])];
            let mut ink = fading(255, None);
            ink.color = BLACK;
            let letters: Vec<(u32, u32)> = pixels(&rig.frame(&[over(WHITE, [ink])]).pixels)
                .filter(|(_, _, p)| *p == BLACK)
                .map(|(x, y, _)| (x, y))
                .collect();
            assert!(letters.len() > 50, "{} inked pixels", letters.len());
            let plain = rig.frame(&line(128, None)).pixels;
            let mut darkening = |layers: &[UiDrawData]| {
                let faded = rig.frame(layers).pixels;
                letters
                    .iter()
                    .map(|&(x, y)| shade(faded.at(x, y)) - shade(plain.at(x, y)))
                    .fold(0.0, f64::max)
            };
            let kept = darkening(&line(128, Some(SHADOW)));
            assert!(kept <= TOLERANCE, "{size} px {color:?}: {kept:.3}");

            // Control: under its own letter a shadow is solid, so a panel
            // stands in for one that fades no faster than the text.
            let as_opaque_as_text = [0.0, 0.0, 0.0, SHADOW.color[3] * 128.0 / 255.0];
            let control = darkening(&[
                over(WHITE, []),
                layer(vec![
                    Item::Panel([0.0, 0.0, 256.0, 256.0], as_opaque_as_text),
                    Item::Text(fading(128, None)),
                ]),
            ]);
            assert!(control > TOLERANCE, "{size} px {color:?}: {control:.3}");
        }
    }
}

/// AC 13 and O8. What the UI layer stores of the shadow alone: its alpha beside
/// the letters, over a layer that starts empty.
#[test]
fn a_fade_lightens_its_shadow_at_every_step() {
    let Some(ctx) = gpu_or_skip("a_fade_lightens_its_shadow_at_every_step") else {
        return;
    };
    const STEPS: u32 = 16;
    let mut rig = Rig::new(ctx);
    rig.clear = wgpu::Color::TRANSPARENT;
    for scale in [1.0, SCALE_4K] {
        let shadow = UiTextShadow {
            outline: SHADOW.outline * scale,
            blur: SHADOW.blur * scale,
            ..SHADOW
        };
        let line = |step: u32, shadow| {
            let mut line = text("-42 HP", [16.0, 40.0], 18.0 * scale);
            line.color[3] = (255 * (STEPS - step) / STEPS) as u8;
            line.shadow = shadow;
            [layer(vec![Item::Text(line)])]
        };
        let letters = rig.frame(&line(0, None)).pixels;
        let beside: Vec<(u32, u32)> = pixels(&letters)
            .filter(|(_, _, p)| p[3] == 0)
            .map(|(x, y, _)| (x, y))
            .collect();
        let mut steps = (0..=STEPS).map(|step| {
            let frame = rig.frame(&line(step, Some(shadow))).pixels;
            let alphas = beside.iter().map(|&(x, y)| frame.at(x, y)[3]);
            alphas.collect::<Vec<u8>>()
        });
        let full = steps.next().expect("the first step");
        let darkest = |alphas: &[u8]| *alphas.iter().max().expect("a target has pixels");
        assert!(
            darkest(&full) > 200,
            "the outline shows: {}",
            darkest(&full)
        );
        let mut before = full.clone();
        for (step, now) in (1..).zip(steps) {
            let what = format!("scale {scale} step {step}");
            for ((&now, &before), &full) in now.iter().zip(&before).zip(&full) {
                assert!(now <= before, "{what}: {before} rose to {now}");
                // Shadows overlap, and the layer rounds after each one.
                let quarter = f64::from(full) / 4.0 + 2.0;
                assert!(
                    f64::from(before - now) <= quarter,
                    "{what}: {before} to {now}"
                );
            }
            let (now_darkest, was) = (darkest(&now), darkest(&before));
            // 0.9 opaque black, cubed with the text, in steps of 1/255.
            let left = f64::from(STEPS - step) / f64::from(STEPS);
            let too_faint = 0.9 * 255.0 * left.powi(3) < 1.0;
            assert!(now_darkest < was || too_faint, "{what}: stays {was}");
            before = now;
        }
        assert_eq!(darkest(&before), 0, "nothing is left at zero opacity");
    }
}

/// The widest blur at the greatest strength, against a Gaussian worked out from
/// the letter's own pixels. Its falloff climbs under two levels a pixel, so any
/// larger step is a visible band.
#[test]
fn a_wide_strong_blur_falls_off_without_bands() {
    let Some(ctx) = gpu_or_skip("a_wide_strong_blur_falls_off_without_bands") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    rig.size = [448, 448];
    rig.clear = wgpu::Color::TRANSPARENT;
    let shadow = UiTextShadow {
        color: [0.0, 0.0, 0.0, 1.0],
        outline: 0.0,
        offset: [0.0, 0.0],
        ..at_every_limit()
    };
    for content in ["I", "M"] {
        let mut draw = |shadow| {
            let mut letter = text(content, [190.0, 170.0], 96.0);
            letter.shadow = shadow;
            rig.frame(&[layer(vec![Item::Text(letter)])]).pixels
        };
        let letter = draw(None);
        let cast = draw(Some(shadow));
        let sigma = shadow.blur / 2.0;
        let ink: Vec<(u32, u32, f32)> = pixels(&letter)
            .filter(|(_, _, p)| p[3] > 0)
            .map(|(x, y, p)| (x, y, f32::from(p[3]) / 255.0))
            .collect();
        let exact = |x: u32, y: u32| {
            let coverage: f32 = ink
                .iter()
                .map(|&(ix, iy, a)| {
                    let (dx, dy) = (x as f32 - ix as f32, y as f32 - iy as f32);
                    a * (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp()
                })
                .sum();
            let whole = 2.0 * std::f32::consts::PI * sigma * sigma;
            255.0 * (coverage / whole * shadow.strength).min(1.0)
        };
        let clear = |x: u32, y: u32| letter.at(x, y)[3] == 0;
        let (mut step, mut apart) = (0, 0.0_f32);
        for (x, y, pixel) in pixels(&cast).filter(|&(x, y, _)| x > 0 && y > 0 && clear(x, y)) {
            for (x, y) in [(x - 1, y), (x, y - 1)] {
                if clear(x, y) {
                    step = step.max(pixel[3].abs_diff(cast.at(x, y)[3]));
                }
            }
            if x % 3 == 0 && y % 3 == 0 {
                apart = apart.max((f32::from(pixel[3]) - exact(x, y)).abs());
            }
        }
        assert!(step <= 2, "{content}: a step of {step} levels");
        assert!(apart <= 3.4, "{content}: {apart:.1} levels off");
    }
}

/// O6. A mask holds the letter on whole pixels, so a hard shadow between pixels
/// is filtered across, and must neither thin nor swell.
#[test]
fn a_hard_shadow_keeps_its_weight_between_pixels() {
    let Some(ctx) = gpu_or_skip("a_hard_shadow_keeps_its_weight_between_pixels") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let hard = UiTextShadow {
        outline: 0.0,
        blur: 0.0,
        offset: [60.0, 0.0],
        strength: 1.0,
        ..SHADOW
    };
    let mut weight = |x| {
        let letter = styled(text("I", [x, 40.0], 24.0), hard);
        let frame = rig.frame(&[over(WHITE, [letter])]).pixels;
        pixels(&frame).map(|(_, _, p)| shade(p)).sum::<f64>()
    };
    let whole = weight(40.0);
    assert!(whole > 20.0, "{whole}");
    for x in [40.25, 40.5, 40.75] {
        let ratio = weight(x) / whole;
        assert!((ratio - 1.0).abs() < 0.03, "at {x}: {ratio:.3}");
    }
}

/// AC 14. The blur never touches the outline channel; strength 0 shows that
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
            // Both sides of one row through the stem, in px of solid shadow.
            let width = |rb: &Readback| {
                let across: f64 = (0..rb.width).map(|x| shade(rb.at(x, row))).sum();
                across / 2.0 / f64::from(SHADOW.color[3])
            };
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

/// AC 23 and O7: alone, then together on one frame, each beside ordinary
/// shadowed text that must not notice.
#[test]
fn styles_and_letters_with_parts_missing_leave_their_neighbors_alone() {
    let test = "styles_and_letters_with_parts_missing_leave_their_neighbors_alone";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let fonts = tempfile::tempdir().expect("a font directory");
    std::fs::write(fonts.path().join("red.ttf"), red_letters()).expect("the font is written");
    let files = FontFamilyFiles::single("red.ttf");
    assert!(
        rig.font_system
            .register_mod_family(fonts.path(), "Red", &files)
    );
    let red = |shadow| UiText {
        shadow,
        ..UiText::new(
            "OX",
            [150.0, 20.0],
            24.0,
            [255; 4],
            FaceRequest::regular("Red"),
        )
    };
    let hard = UiTextShadow {
        outline: 0.0,
        blur: 0.0,
        offset: [8.0, 6.0],
        strength: 1.0,
        ..SHADOW
    };
    let no_rim = UiTextShadow {
        outline: 0.0,
        ..SHADOW
    };
    let rim_only = UiTextShadow {
        strength: 0.0,
        ..SHADOW
    };
    let at = |content, x, y| text(content, [x, y], 24.0);
    let odd = [
        ("spaces", shadowed("   ", 150.0, 60.0)),
        ("empty", shadowed("", 150.0, 60.0)),
        ("blur 0", styled(at("K", 150.0, 60.0), hard)),
        ("outline 0", styled(at("Kg", 150.0, 100.0), no_rim)),
        ("strength 0", styled(at("Kg", 150.0, 140.0), rim_only)),
        ("color letters", red(Some(SHADOW))),
    ];

    let ordinary = || shadowed("AMMO 12", 10.0, 60.0);
    let alone = rig.frame(&[over(WHITE, [ordinary()])]).pixels;
    let beside = |x: u32| x < 130;
    let mut unchanged = |texts: Vec<UiText>, what: &str| {
        let layers = [over(WHITE, texts.into_iter().chain([ordinary()]))];
        let frame = valid_frame(&mut rig, &layers, what);
        for (x, y, pixel) in pixels(&frame.pixels).filter(|&(x, _, _)| beside(x)) {
            assert_eq!(pixel, alone.at(x, y), "{what}: ({x}, {y})");
        }
        frame
    };
    for (what, text) in &odd {
        let frame = unchanged(vec![text.clone()], what);
        let shows = pixels(&frame.pixels).any(|(x, _, p)| !beside(x) && shade(p) > 0.1);
        let inkless = ["spaces", "empty"].contains(what);
        assert_eq!(shows, !inkless, "{what}");
        assert_eq!(frame.stats.shadow_masks_built > 0, !inkless, "{what}");
    }
    let together = odd.iter().map(|(_, text)| text.clone()).collect();
    let together = unchanged(together, "together").pixels;

    let mut draw = |texts: Vec<UiText>| rig.frame(&[over(WHITE, texts)]).pixels;
    // Blur 0 casts the letter itself. A letter between whole pixels would cast
    // its shape filtered across, so this one starts on a pixel.
    let mut cast = at("K", 158.0, 66.0);
    cast.color = [0, 0, 0, 230];
    let copy = draw(vec![cast, at("K", 150.0, 60.0)]);
    let hard_shadow = draw(vec![odd[2].1.clone()]);
    assert_close(&hard_shadow, &copy, 3, "a hard-edged shadow");

    // Strength 0 leaves the outline that blur 0 leaves.
    let outline = UiTextShadow {
        blur: 0.0,
        ..rim_only
    };
    let outline = draw(vec![styled(at("Kg", 150.0, 140.0), outline)]);
    let no_blur = draw(vec![odd[4].1.clone()]);
    assert_close(&no_blur, &outline, 1, "an outline alone");

    // With no rim nothing is as dark as one, and the blur still shows.
    let rimless = draw(vec![odd[3].1.clone()]);
    let rimless = pixels(&rimless)
        .map(|(_, _, p)| shade(p))
        .fold(0.0, f64::max);
    assert!((0.2..0.8).contains(&rimless), "{rimless}");

    // The letters keep their own red, and cast the style's black.
    let is_red = |p: [u8; 4]| p[0] > 200 && p[1] < 20 && p[2] < 20;
    let drawn = pixels(&together).filter(|&(_, y, p)| y < 55 && is_red(p));
    assert!(drawn.count() > 50, "the font's own colors draw");
    let plain = draw(vec![red(None)]);
    let mut cast = 0;
    for (x, y, pixel) in pixels(&together).filter(|&(x, y, _)| !beside(x) && y < 55) {
        if plain.at(x, y) == [255; 4] && pixel != [255; 4] {
            assert!(pixel[0] == pixel[1] && pixel[1] == pixel[2], "{pixel:?}");
            cast += usize::from(shade(pixel) > 0.8);
        }
    }
    assert!(cast > 20, "{cast} pixels of outline");
}

/// Chakra Petch with every letter drawn in red by the font itself.
fn red_letters() -> Vec<u8> {
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/fonts/chakra-petch");
    let font = std::fs::read(fonts.join("ChakraPetch-Regular.ttf")).expect("a dev font");
    let u16_at = |at: usize| u16::from_be_bytes([font[at], font[at + 1]]);
    let u32_at = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().expect("4 bytes"));
    let mut tables: Vec<([u8; 4], Vec<u8>)> = (0..usize::from(u16_at(4)))
        .map(|table| 12 + 16 * table)
        .map(|record| {
            let tag = font[record..record + 4].try_into().expect("a tag");
            let (start, len) = (u32_at(record + 8) as usize, u32_at(record + 12) as usize);
            (tag, font[start..start + len].to_vec())
        })
        .collect();
    let maxp = tables.iter().find(|(tag, _)| tag == b"maxp");
    let maxp = &maxp.expect("a glyph count").1;
    let glyphs = u16::from_be_bytes([maxp[4], maxp[5]]);

    // One base record and one layer per glyph, both the glyph itself.
    let mut colr = Vec::new();
    let layers_at = 14 + 6 * u32::from(glyphs);
    colr.extend([0u16, glyphs].iter().flat_map(|v| v.to_be_bytes()));
    colr.extend([14, layers_at].iter().flat_map(|v: &u32| v.to_be_bytes()));
    colr.extend(glyphs.to_be_bytes());
    colr.extend(
        (0..glyphs)
            .flat_map(|g| [g, g, 1])
            .flat_map(u16::to_be_bytes),
    );
    colr.extend((0..glyphs).flat_map(|g| [g, 0]).flat_map(u16::to_be_bytes));
    tables.push((*b"COLR", colr));
    // One palette of one color, blue first.
    let mut cpal = Vec::new();
    cpal.extend(
        [0u16, 1, 1, 1, 0, 14, 0]
            .iter()
            .flat_map(|v| v.to_be_bytes()),
    );
    cpal.extend([0, 0, 255, 255]);
    tables.push((*b"CPAL", cpal));
    tables.sort_by_key(|(tag, _)| *tag);

    let mut out = font[..4].to_vec();
    let count = tables.len() as u16;
    let power = 1 << count.ilog2();
    let search = [
        count,
        power * 16,
        power.ilog2() as u16,
        (count - power) * 16,
    ];
    out.extend(search.iter().flat_map(|v| v.to_be_bytes()));
    let mut at = 12 + 16 * tables.len() as u32;
    for (tag, data) in &tables {
        out.extend(tag);
        // Readers of installed fonts skip the checksum.
        let record = [0, at, data.len() as u32];
        out.extend(record.iter().flat_map(|v| v.to_be_bytes()));
        at += (data.len() as u32).next_multiple_of(4);
    }
    for (_, data) in tables {
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

#[test]
fn a_shadow_that_can_show_nothing_draws_as_none() {
    let test = "a_shadow_that_can_show_nothing_draws_as_none";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let plain = rig.frame(&[over(WHITE, [text("AMMO 12", [20.0, 40.0], 24.0)])]);
    let clear = |alpha| UiTextShadow {
        color: [0.0, 0.0, 0.0, alpha],
        ..SHADOW
    };
    let nothing = UiTextShadow {
        outline: 0.0,
        strength: 0.0,
        ..SHADOW
    };
    for (what, shadow) in [
        ("zero alpha", clear(0.0)),
        ("negative alpha", clear(-1.0)),
        ("no outline at strength 0", nothing),
    ] {
        let frame = rig.frame(&[over(
            WHITE,
            [styled(shadowed("AMMO 12", 20.0, 40.0), shadow)],
        )]);
        let work = (frame.stats.shadow_masks_built, frame.stats.shadow_uploads);
        assert_eq!(work, (0, 0), "{what}");
        assert_close(&frame.pixels, &plain.pixels, 0, what);
    }
}

/// AC 27. The mask shader reads its source only in loops over the two radii,
/// which the vertex stage cuts to the constants the sample cap is asserted on.
#[test]
fn the_mask_shaders_loops_stop_at_the_sample_caps_radii() {
    let loops: Vec<&str> = MASK_WGSL
        .lines()
        .map(str::trim)
        .filter(|line| {
            ["for", "while", "loop"]
                .iter()
                .any(|kind| line.starts_with(kind))
        })
        .collect();
    let over_radius =
        |axis| format!("for (var i = -in.radii.{axis}; i <= in.radii.{axis}; i++) {{");
    assert_eq!(
        loops,
        [over_radius("y"), over_radius("x"), over_radius("x")]
    );
    let writes: Vec<&str> = MASK_WGSL
        .lines()
        .map(str::trim)
        .filter(|line| line.contains("radii ="))
        .collect();
    assert_eq!(
        writes,
        ["out.radii = min(vec2<i32>(tile.radii), vec2<i32>(MAX_OUTLINE_RADIUS, MAX_BLUR_RADIUS));"]
    );
}

/// AC 28. The largest title the dev mod draws, at 4K.
#[test]
fn a_shadow_at_every_limit_draws_or_falls_back() {
    let test = "a_shadow_at_every_limit_draws_or_falls_back";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    const TITLE: f32 = 32.0 * SCALE_4K;
    let title = |content, x, y| styled(text(content, [x, y], TITLE), at_every_limit());
    let mut rig = Rig::new(ctx);
    rig.size = [1024, 448];
    let layers = [
        over(WHITE, []),
        layer(vec![
            Item::Panel([0.0, 0.0, 1024.0, 448.0], WHITE),
            Item::Text(title("REACTOR 12", 140.0, 100.0)),
        ]),
    ];
    let frame = valid_frame(&mut rig, &layers, "a title at every limit");
    // R, E, A, C, T, O, 1 and 2.
    assert_eq!(frame.stats.shadow_masks_built, 8);
    assert!(pixels(&frame.pixels).any(|(_, _, p)| shade(p) > 0.85));

    // More than this device's shadow atlas holds, partly out of view. Larger
    // letters would fill glyphon's atlas first.
    let mut rig = pinned_atlas_rig().expect("the adapter opened above");
    let lines = [
        ("ABCDEFGHIJKLMNOP", -12.0, -10.0),
        ("QRSTUVWXYZabcdef", 8.0, 40.0),
        ("ghijklmnopqrstuv", 60.0, 120.0),
        ("wxyz0123456789", 8.0, 236.0),
    ]
    .map(|(content, x, y)| styled(text(content, [x, y], 24.0), at_every_limit()));
    let frame = valid_frame(&mut rig, &[over(WHITE, lines)], "a full atlas");
    let built = frame.stats.shadow_masks_built;
    assert!((1..62).contains(&built), "{built} of 62 masks fit");
}
