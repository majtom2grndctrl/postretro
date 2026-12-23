// Headless pixel and counter tests for text shadows: what a shadow darkens,
// what it leaves alone, and which frames build masks or upload.
//
// Positions, sizes and shadow lengths are device pixels, as in
// `text_prepare_gate_test`.
//
// See: context/lib/ui.md §5

use postretro_ui::UiTextShadow;

use super::text_prepare_gate_test::{Item, Rig, layer, pinned_atlas_rig, text};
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
const BLACK: [u8; 4] = [0, 0, 0, 255];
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

fn pixels(rb: &Readback) -> impl Iterator<Item = (u32, u32, [u8; 4])> + '_ {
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

/// Two rows close enough that the lower one's shadow reaches the upper one's
/// letters.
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
        blur: 20.0,
        ..SHADOW
    };
    let rows: Vec<UiText> = ["ABCDEFGH", "IJKLMNOP", "QRSTUVWX", "YZ012345"]
        .into_iter()
        .enumerate()
        .map(|(i, row)| UiText {
            shadow: Some(wide),
            ..text(row, [4.0, 4.0 + 44.0 * i as f32], 40.0)
        })
        .collect();
    let mut together = Rig::new(ctx);
    let all = [over(WHITE, rows.clone())];
    let frame = together.frame(&all);
    assert_eq!(frame.stats.shadow_masks_built, 32);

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
