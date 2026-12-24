// Headless pixel and counter tests for text shadows: what a shadow darkens,
// what it leaves alone, and which frames build masks or upload.
//
// Positions, sizes and shadow lengths are device pixels, as in
// `text_prepare_gate_test`.
//
// See: context/lib/ui.md §5

use postretro_ui::UiTextShadow;
use postretro_ui::descriptor::FontWeight;

use super::text::TEXT_RECLAIM_CADENCE;
use super::text_prepare_gate_test::{H, Item, Rig, W, layer, pinned_atlas_rig, text};
use super::tree::UiDrawData;
use super::{TextPrepareStats, UiText};
use crate::render::gpu_test_harness::{Readback, gpu_or_skip};

pub(super) const SHADOW: UiTextShadow = UiTextShadow {
    color: [0.0, 0.0, 0.0, 0.9],
    outline: 1.0,
    blur: 4.0,
    offset: [0.0, 0.0],
    strength: 1.6,
};
pub(super) const WHITE: [f32; 4] = [1.0; 4];
pub(super) const BLACK: [u8; 4] = [0, 0, 0, 255];
const SIZE: f32 = 24.0;

pub(super) fn shadowed(content: &str, x: f32, y: f32) -> UiText {
    UiText {
        shadow: Some(SHADOW),
        ..text(content, [x, y], SIZE)
    }
}

/// `texts` in one run over a panel that covers the target.
pub(super) fn over(color: [f32; 4], texts: impl IntoIterator<Item = UiText>) -> UiDrawData {
    let mut items = vec![Item::Panel([0.0, 0.0, 256.0, 256.0], color)];
    items.extend(texts.into_iter().map(Item::Text));
    layer(items)
}

pub(super) fn pixels(rb: &Readback) -> impl Iterator<Item = (u32, u32, [u8; 4])> + '_ {
    (0..rb.height).flat_map(move |y| (0..rb.width).map(move |x| (x, y, rb.at(x, y))))
}

pub(super) fn darkest(rb: &Readback) -> u8 {
    pixels(rb)
        .map(|(_, _, p)| p[0])
        .min()
        .expect("a target has pixels")
}

fn count_where(rb: &Readback, keep: impl Fn(u32, u32, [u8; 4]) -> bool) -> usize {
    pixels(rb).filter(|&(x, y, p)| keep(x, y, p)).count()
}

/// AC 9.
#[test]
fn white_bare_text_on_white_shows_only_with_a_shadow() {
    let Some(ctx) = gpu_or_skip("white_bare_text_on_white_shows_only_with_a_shadow") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let plain = rig.frame(&[over(WHITE, [text("SEATS 2", [20.0, 40.0], SIZE)])]);
    assert_eq!(darkest(&plain.pixels), 255);

    let shadow = rig.frame(&[over(WHITE, [shadowed("SEATS 2", 20.0, 40.0)])]);
    // 0.9 opaque black over white leaves 0.1 linear, about 89 in sRGB.
    assert!(
        (85..=110).contains(&darkest(&shadow.pixels)),
        "the outline's darkest pixel is {}",
        darkest(&shadow.pixels),
    );
    let letters = count_where(&shadow.pixels, |x, y, p| {
        (20..110).contains(&x) && (40..70).contains(&y) && p[0] == 255
    });
    assert!(letters > 200, "the letters' own color shows: {letters}");
}

#[test]
fn new_text_matches_a_fresh_pass_on_its_first_frame() {
    let Some(ctx) = gpu_or_skip("new_text_matches_a_fresh_pass_on_its_first_frame") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let first = [over(WHITE, [shadowed("AMMO 12", 20.0, 40.0)])];
    let frame = rig.frame(&first);
    // A, M, O, 1 and 2; the space has no ink.
    assert_eq!(frame.stats.shadow_masks_built, 5);
    rig.assert_matches_reference(&frame, &first, "first frame");

    let next = [over(WHITE, [shadowed("AMMO 34", 20.0, 40.0)])];
    let frame = rig.frame(&next);
    assert_eq!(frame.stats.shadow_masks_built, 2);
    let mut fresh = Rig::new(gpu_or_skip("fresh pass").expect("the adapter opened above"));
    let reference = fresh.frame(&next);
    // Tiles sit elsewhere in the fresh atlas, so filtering may round apart.
    assert_close(&frame.pixels, &reference.pixels, 1, "text that changed");
}

pub(super) fn assert_close(a: &Readback, b: &Readback, tolerance: u8, what: &str) {
    let apart = count_where(a, |x, y, p| {
        let other = b.at(x, y);
        (0..4).any(|c| p[c].abs_diff(other[c]) > tolerance)
    });
    assert_eq!(
        apart, 0,
        "{what}: {apart} pixels differ by over {tolerance}"
    );
}

#[test]
fn a_settled_frame_builds_uploads_and_prepares_nothing() {
    let Some(ctx) = gpu_or_skip("a_settled_frame_builds_uploads_and_prepares_nothing") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let layers = [over(WHITE, [shadowed("AMMO 12", 20.0, 40.0)])];
    let first = rig.frame(&layers);
    assert!(first.stats.shadow_masks_built > 0 && first.stats.shadow_uploads > 0);

    let settled = rig.frame(&layers);
    assert_eq!(settled.stats, TextPrepareStats::default());
    assert_close(&settled.pixels, &first.pixels, 0, "settled");
}

#[test]
fn a_changing_number_builds_no_mask_once_its_digits_are_seen() {
    let Some(ctx) = gpu_or_skip("a_changing_number_builds_no_mask_once_its_digits_are_seen") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let number = |n: &str| [over(WHITE, [shadowed(n, 20.0, 40.0)])];
    assert_eq!(
        rig.frame(&number("0123456789")).stats.shadow_masks_built,
        10
    );
    for n in ["100", "99", "42", "7"] {
        let frame = rig.frame(&number(n));
        assert_eq!(frame.stats.shadow_masks_built, 0, "{n}");
        assert_eq!(frame.stats.shadow_uploads, 1, "{n}");
        assert!(darkest(&frame.pixels) < 128, "{n} lost its shadow");
    }
}

#[test]
fn changing_how_a_shadow_draws_builds_no_mask() {
    let Some(ctx) = gpu_or_skip("changing_how_a_shadow_draws_builds_no_mask") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let base = shadowed("AMMO", 20.0, 40.0);
    rig.frame(&[over(WHITE, [base.clone()])]);
    let restyled = |shadow| UiText {
        shadow: Some(shadow),
        ..base.clone()
    };
    let changes = [
        (
            "color",
            restyled(UiTextShadow {
                color: [0.5, 0.0, 0.0, 1.0],
                ..SHADOW
            }),
        ),
        (
            "strength",
            restyled(UiTextShadow {
                strength: 0.5,
                ..SHADOW
            }),
        ),
        (
            "offset",
            restyled(UiTextShadow {
                offset: [3.0, 5.0],
                ..SHADOW
            }),
        ),
        (
            "opacity",
            UiText {
                color: [255, 255, 255, 128],
                ..base.clone()
            },
        ),
    ];
    for (what, change) in changes {
        let stats = rig.frame(&[over(WHITE, [change])]).stats;
        assert_eq!(
            (stats.shadow_masks_built, stats.shadow_uploads),
            (0, 1),
            "{what}"
        );
    }
}

/// AC 10. Two rows close enough that the lower one's shadow reaches the upper
/// one's letters.
#[test]
fn stacked_rows_keep_the_upper_rows_letter_color() {
    let Some(ctx) = gpu_or_skip("stacked_rows_keep_the_upper_rows_letter_color") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let (upper, lower) = (shadowed("gjpqy", 20.0, 40.0), shadowed("MMMM", 20.0, 56.0));
    let alone = rig.frame(&[over(BLACK.map(|c| f32::from(c) / 255.0), [upper.clone()])]);
    let letters: Vec<(u32, u32)> = pixels(&alone.pixels)
        .filter(|(_, _, p)| p[0] == 255)
        .map(|(x, y, _)| (x, y))
        .collect();
    assert!(!letters.is_empty());

    // Control: the lower row's shadow does fall on the upper row's letters.
    let below = rig.frame(&[over(WHITE, [lower.clone()])]);
    let shaded = letters
        .iter()
        .filter(|&&(x, y)| below.pixels.at(x, y)[0] < 200)
        .count();
    assert!(shaded > 0, "the rows are too far apart to test");

    let both = rig.frame(&[over(WHITE, [upper, lower])]);
    for &(x, y) in &letters {
        assert_eq!(both.pixels.at(x, y), [255; 4], "letter pixel ({x}, {y})");
    }
}

/// AC 10.
#[test]
fn a_panel_painted_over_text_covers_its_shadow() {
    let Some(ctx) = gpu_or_skip("a_panel_painted_over_text_covers_its_shadow") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let covered = layer(vec![
        Item::Text(shadowed("COVERED", 20.0, 40.0)),
        Item::Panel([0.0, 0.0, 256.0, 256.0], WHITE),
    ]);
    assert_eq!(darkest(&rig.frame(&[covered]).pixels), 255);
    let layers = [
        over(WHITE, [shadowed("COVERED", 20.0, 40.0)]),
        over(WHITE, []),
    ];
    assert_eq!(darkest(&rig.frame(&layers).pixels), 255);
}

#[test]
fn a_glyph_two_texts_share_builds_one_mask() {
    let Some(ctx) = gpu_or_skip("a_glyph_two_texts_share_builds_one_mask") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let layers = [
        over(
            WHITE,
            [shadowed("A", 20.0, 40.0), shadowed("AA", 60.3, 40.0)],
        ),
        layer(vec![Item::Text(shadowed("A", 20.0, 100.0))]),
    ];
    assert_eq!(rig.frame(&layers).stats.shadow_masks_built, 1);
}

/// AC 23.
#[test]
fn text_with_no_ink_builds_no_mask() {
    let Some(ctx) = gpu_or_skip("text_with_no_ink_builds_no_mask") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let texts = [shadowed("   ", 20.0, 40.0), shadowed("", 60.0, 40.0)];
    let frame = rig.frame(&[over(WHITE, texts)]);
    assert_eq!(frame.stats.shadow_masks_built, 0);
    assert_eq!(frame.stats.shadow_uploads, 0);
}

#[test]
fn drifting_text_builds_no_mask_and_keeps_its_shadow() {
    let Some(ctx) = gpu_or_skip("drifting_text_builds_no_mask_and_keeps_its_shadow") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let at = |x: f32, y: f32| [over(WHITE, [shadowed("-42", x, y)])];
    let still = rig.frame(&at(40.0, 40.0));
    let shade = |rb: &Readback| -> u64 { pixels(rb).map(|(_, _, p)| u64::from(255 - p[0])).sum() };
    let expected = shade(&still.pixels) as f64;
    for step in 1..=32 {
        let drift = step as f32 / 16.0;
        for (x, y) in [(40.0 + drift, 40.0), (40.0, 40.0 + drift)] {
            let frame = rig.frame(&at(x, y));
            assert_eq!(frame.stats.shadow_masks_built, 0, "at ({x}, {y})");
            let ratio = shade(&frame.pixels) as f64 / expected;
            assert!((0.9..1.1).contains(&ratio), "shade {ratio} at ({x}, {y})");
        }
    }
}

/// AC 11.
#[test]
fn a_scroll_viewport_cuts_a_shadow_at_its_edge() {
    let Some(ctx) = gpu_or_skip("a_scroll_viewport_cuts_a_shadow_at_its_edge") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let clip = [32.0, 44.0, 60.0, 12.0];
    let mut draw = over(WHITE, []);
    draw.set_clip(Some(clip));
    draw.push_text(shadowed("CLIPPED", 20.0, 36.0));
    draw.set_clip(None);
    let frame = rig.frame(&[draw]);
    let inside = |x: u32, y: u32| (32..92).contains(&x) && (44..56).contains(&y);
    assert!(count_where(&frame.pixels, |x, y, p| inside(x, y) && p[0] < 128) > 0);
    assert_eq!(
        count_where(&frame.pixels, |x, y, p| !inside(x, y) && p[0] != 255),
        0
    );
}

/// More new letters than one scratch page holds, against the same letters
/// built a few per frame.
#[test]
fn letters_built_over_several_scratch_pages_match_letters_built_apart() {
    let test = "letters_built_over_several_scratch_pages_match_letters_built_apart";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let wide = UiTextShadow {
        outline: 12.0,
        blur: 8.0,
        ..SHADOW
    };
    let rows: Vec<UiText> = ["ABCDEFGH", "IJKLMNOP", "QRSTUVWX", "YZ012345"]
        .into_iter()
        .enumerate()
        .flat_map(|(i, row)| [(row, i, 60.0), (row, i, 72.0)])
        .map(|(row, i, size)| UiText {
            shadow: Some(wide),
            ..text(row, [4.0, 4.0 + 10.0 * i as f32], size)
        })
        .collect();
    let mut together = Rig::new(ctx);
    let all = [over(WHITE, rows.clone())];
    let frame = together.frame(&all);
    assert_eq!(frame.stats.shadow_masks_built, 64);
    let shadows = together.text().shadows_for_test();
    assert!(shadows.pages_for_test() > 1);

    let mut apart = Rig::new(gpu_or_skip(test).expect("the adapter opened above"));
    for row in &rows {
        apart.frame(&[over(WHITE, [row.clone()])]);
    }
    let reference = apart.frame(&all);
    assert_eq!(reference.stats.shadow_masks_built, 0);
    assert_close(&frame.pixels, &reference.pixels, 1, "several pages");
}

#[test]
fn a_letter_larger_than_a_scratch_page_draws_with_its_shadow() {
    let Some(ctx) = gpu_or_skip("a_letter_larger_than_a_scratch_page_draws_with_its_shadow") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let huge = UiText {
        shadow: Some(SHADOW),
        ..text("H", [-60.0, -400.0], 900.0)
    };
    let frame = rig.frame(&[over(WHITE, [huge])]);
    assert_eq!(frame.stats.shadow_masks_built, 1);
    assert!(darkest(&frame.pixels) < 128);
}

/// The letters fail to fit glyphon's atlas while some of their masks fit the
/// shadow atlas.
#[test]
fn a_span_whose_letters_fail_to_prepare_draws_no_shadow() {
    let test = "a_span_whose_letters_fail_to_prepare_draws_no_shadow";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = pinned_atlas_rig().expect("the adapter opened above");
    let rows = |size: f32| {
        [
            "ABCDEFGHIJKLM",
            "NOPQRSTUVWXYZ",
            "abcdefghijklm",
            "0123456789&%$",
        ]
        .into_iter()
        .enumerate()
        .map(move |(i, row)| UiText {
            shadow: Some(SHADOW),
            ..text(row, [4.0, 4.0 + 60.0 * i as f32], size)
        })
    };
    let failed = rig.frame(&[over(WHITE, rows(60.0))]);
    assert!(failed.stats.atlas_full_recovered);
    assert_eq!(darkest(&failed.pixels), 255);

    let fits = rig.frame(&[over(WHITE, rows(12.0))]);
    assert!(darkest(&fits.pixels) < 128, "letters and shadows return");
}

#[test]
fn a_mask_that_does_not_fit_leaves_its_letter_drawn() {
    let test = "a_mask_that_does_not_fit_leaves_its_letter_drawn";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = pinned_atlas_rig().expect("the adapter opened above");
    let black = |shadow| {
        ["ABCDEFGHI", "JKLMNOPQR", "STUVWXYZ0"]
            .into_iter()
            .enumerate()
            .map(move |(i, row)| UiText {
                shadow,
                color: BLACK,
                ..text(row, [4.0, 4.0 + 60.0 * i as f32], 28.0)
            })
    };
    let wide = UiTextShadow {
        outline: 16.0,
        color: [1.0, 0.0, 0.0, 1.0],
        ..SHADOW
    };
    let plain = rig.frame(&[over(WHITE, black(None))]);
    let crowded = rig.frame(&[over(WHITE, black(Some(wide)))]);
    let built = crowded.stats.shadow_masks_built;
    assert!((1..27).contains(&built), "{built} of 27 masks fit");
    let ink = |rb: &Readback| {
        pixels(rb)
            .filter(|(_, _, p)| *p == BLACK)
            .map(|(x, y, _)| (x, y))
            .collect::<Vec<_>>()
    };
    assert!(!ink(&plain.pixels).is_empty());
    assert_eq!(ink(&plain.pixels), ink(&crowded.pixels));
}

/// A theme reload restyles every shadow at once, and a resize every letter.
#[test]
fn a_restyle_and_a_resize_draw_whole_shadows_on_their_first_frame() {
    let test = "a_restyle_and_a_resize_draw_whole_shadows_on_their_first_frame";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let screen = |shadow, scale: f32| {
        let line = |content, y: f32| UiText {
            shadow: Some(shadow),
            ..text(content, [20.0 * scale, y * scale], SIZE * scale)
        };
        [
            over(WHITE, [line("HULL 80", 30.0)]),
            layer(vec![Item::Text(line("AMMO 12", 80.0))]),
        ]
    };
    let themed = UiTextShadow {
        color: [0.3, 0.0, 0.1, 1.0],
        outline: 2.0,
        blur: 9.0,
        offset: [1.0, 3.0],
        strength: 2.0,
    };
    rig.frame(&screen(SHADOW, 1.0));
    let restyled = rig.frame(&screen(themed, 1.0));
    let reference = rig.reference(&screen(themed, 1.0));
    assert_close(&restyled.pixels, &reference, 1, "restyled");

    rig.size = [384, 288];
    let resized = rig.frame(&screen(themed, 1.5));
    let reference = rig.reference(&screen(themed, 1.5));
    assert_close(&resized.pixels, &reference, 1, "resized");
}

#[test]
fn a_change_builds_only_the_masks_it_needs() {
    let Some(ctx) = gpu_or_skip("a_change_builds_only_the_masks_it_needs") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let base = shadowed("AMMO", 20.0, 40.0);
    let styled = |outline, blur| UiText {
        shadow: Some(UiTextShadow {
            outline,
            blur,
            ..SHADOW
        }),
        ..base.clone()
    };
    let bold = UiText {
        weight: FontWeight::try_from(700.0).expect("a valid weight"),
        ..base.clone()
    };
    let larger = UiText {
        font_size: 25.0,
        ..base.clone()
    };
    for (what, text, masks) in [
        ("first", base.clone(), 3),
        ("a new character", shadowed("AMMO1", 20.0, 40.0), 1),
        ("size", larger, 3),
        ("face", bold, 3),
        ("blur", styled(1.0, 5.0), 3),
        ("outline", styled(3.0, 4.0), 3),
        ("an outline of as many whole pixels", styled(2.5, 4.0), 0),
        ("back", base.clone(), 0),
    ] {
        let stats = rig.frame(&[over(WHITE, [text])]).stats;
        assert_eq!(stats.shadow_masks_built, masks, "{what}");
    }
}

#[test]
fn known_digits_build_no_mask_across_a_letter_atlas_reclaim() {
    let test = "known_digits_build_no_mask_across_a_letter_atlas_reclaim";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let hud = |n: &str| {
        [
            over(WHITE, [shadowed("HP", 20.0, 20.0)]),
            layer(vec![Item::Text(shadowed(n, 20.0, 70.0))]),
        ]
    };
    rig.frame(&hud("0123456789"));
    let mut reclaims = 0;
    for n in 0..TEXT_RECLAIM_CADENCE + 5 {
        let layers = hud(&(n * 37).to_string());
        let frame = rig.frame(&layers);
        assert_eq!(frame.stats.shadow_masks_built, 0, "frame {n}");
        if frame.stats.reclaimed {
            reclaims += 1;
            assert_close(&frame.pixels, &rig.reference(&layers), 1, "reclaim");
        }
    }
    assert_eq!(reclaims, 1);
}

#[test]
fn a_long_passage_builds_one_mask_per_distinct_letter() {
    let Some(ctx) = gpu_or_skip("a_long_passage_builds_one_mask_per_distinct_letter") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let passage = "the reactor core is failing so get to the lift before the doors seal";
    let lines = (0..8).map(|row| UiText {
        shadow: Some(SHADOW),
        ..text(passage, [4.0, 4.0 + 20.0 * row as f32], 14.0)
    });
    let distinct: std::collections::HashSet<char> =
        passage.chars().filter(|c| !c.is_whitespace()).collect();
    let frame = rig.frame(&[over(WHITE, lines)]);
    assert_eq!(frame.stats.shadow_masks_built as usize, distinct.len());
}

/// How much of the white behind it a pixel lost, in linear light.
pub(super) fn shade(pixel: [u8; 4]) -> f64 {
    let c = f64::from(pixel[0]) / 255.0;
    1.0 - if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// O6 and AC 14. A capital I is one upright stem, so its outline has two sides
/// and two ends. Darkness on each side of the stem, or of its middle.
#[test]
fn a_thin_outline_stays_even_as_its_text_drifts() {
    let Some(ctx) = gpu_or_skip("a_thin_outline_stays_even_as_its_text_drifts") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    let about = |shades: &[f64], middle: f64| {
        let mut halves = [0.0; 2];
        for (at, shade) in shades.iter().enumerate() {
            let at = at as f64;
            if at <= middle {
                halves[0] += shade * if at == middle { 0.5 } else { 1.0 };
            }
            if at >= middle {
                halves[1] += shade * if at == middle { 0.5 } else { 1.0 };
            }
        }
        halves
    };
    let darkest = |shades: &[f64], from: usize, to: usize| {
        let columns = (from..to).max_by(|&a, &b| shades[a].total_cmp(&shades[b]));
        columns.expect("a target has columns")
    };
    // Split at the lightest column between the two sides' darkest.
    let sides = |columns: &[f64]| {
        let one = darkest(columns, 0, columns.len());
        let left = darkest(columns, 0, one - 1);
        let right = darkest(columns, one + 2, columns.len());
        let two = if columns[left] > columns[right] {
            left
        } else {
            right
        };
        let between = one.min(two)..one.max(two) + 1;
        let stem = between.min_by(|&a, &b| columns[a].total_cmp(&columns[b]));
        about(columns, stem.expect("the sides differ") as f64)
    };
    let ends = |rows: &[f64]| {
        let first = rows.iter().position(|&s| s > 0.05).expect("an outline");
        let last = rows.iter().rposition(|&s| s > 0.05).expect("an outline");
        about(rows, (first + last) as f64 / 2.0)
    };
    let outline_only = UiTextShadow {
        blur: 0.0,
        strength: 0.0,
        ..SHADOW
    };
    let wide_blur = UiTextShadow {
        blur: 32.0,
        ..SHADOW
    };
    let under_wide_blur = UiTextShadow {
        strength: 0.0,
        ..wide_blur
    };
    for (name, shadow) in [
        ("outline alone", outline_only),
        ("default", SHADOW),
        ("outline alone, blur 32", under_wide_blur),
        ("blur 32", wide_blur),
    ] {
        for size in [18.0, 24.0, 40.0] {
            let mut measure = |x: f32, y: f32| {
                let line = UiText {
                    shadow: Some(shadow),
                    ..text("I", [x, y], size)
                };
                let frame = rig.frame(&[over(WHITE, [line])]);
                let shades = |across: bool| -> Vec<f64> {
                    let (outer, inner) = if across { (W, H) } else { (H, W) };
                    (0..outer)
                        .map(|a| {
                            let at = |b| if across { (a, b) } else { (b, a) };
                            (0..inner)
                                .map(|b| shade(frame.pixels.at(at(b).0, at(b).1)))
                                .sum()
                        })
                        .collect()
                };
                (sides(&shades(true)), ends(&shades(false)), frame.stats)
            };
            measure(60.0, 40.0);
            let mut settled: Option<[f64; 2]> = None;
            for step in 0..=32 {
                let drift = step as f32 / 16.0;
                let ([left, right], _, stats) = measure(60.0 + drift, 40.0);
                assert_eq!(stats.shadow_masks_built, 0);
                let ratio = left.max(right) / left.min(right);
                let what = format!("{name} at {size} px, step {step}");
                assert!(ratio <= 1.5, "{what}: left {left:.2} right {right:.2}");

                let (_, now, stats) = measure(60.0, 40.0 + drift);
                assert_eq!(stats.shadow_masks_built, 0);
                let first = *settled.get_or_insert(now);
                for (end, first) in now.iter().zip(first) {
                    assert!((end - first).abs() < 1e-3, "{what}: {now:?}");
                }
            }
        }
    }
}
