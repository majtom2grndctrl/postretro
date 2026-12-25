// Headless tests for the shadow atlas on a device whose textures go up to 256,
// where a few dozen wide shadows fill it. Every frame reads as a fresh pass
// draws it while the live set fits, and holds still while it does not.
// See: context/lib/ui.md §5

use postretro_memory::Family;
use postretro_test_log_capture::LogCapture;
use postretro_ui::tree::UiDrawData;
use postretro_ui::{UiText, UiTextShadow};

use super::atlas::Effort;
use crate::render::gpu_test_harness::{Readback, gpu_or_skip};
use crate::render::ui::TextPrepareStats;
use crate::render::ui::text_test_fixtures::{
    Item, Rig, SHADOW, WHITE, assert_close, layer, over, pinned_atlas_rig, shadowed, text,
};

const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const SHORTAGE: &str = "text shadows on screen outgrow";

/// About thirty of these at 20 px fill a 256 atlas.
const WIDE: UiTextShadow = UiTextShadow {
    outline: 12.0,
    ..SHADOW
};

fn wide(content: &str, x: f32, y: f32, size: f32) -> UiText {
    UiText {
        shadow: Some(WIDE),
        ..text(content, [x, y], size)
    }
}

/// A rig on a 256 device, its letters drawn all by the worker or all by the
/// frame thread.
fn small_rig(worker: bool) -> Rig {
    let mut rig = pinned_atlas_rig().expect("the adapter opened above");
    let shadows = rig.text().shadows_for_test();
    shadows.use_worker_for_test(worker);
    if worker {
        shadows.new_letters.worker_mut().finish_every_batch();
    }
    rig
}

fn effort(rig: &mut Rig) -> Effort {
    rig.text().shadows_for_test().effort_for_test()
}

fn denied(rig: &mut Rig) -> usize {
    rig.text().shadows_for_test().atlas.denied()
}

fn assert_fresh(rig: &Rig, pixels: &Readback, layers: &[UiDrawData], what: &str) {
    assert_close(pixels, &rig.reference(layers), 1, what);
}

/// Pixels of rows `y0..y1`.
fn rows(rb: &Readback, y0: u32, y1: u32) -> &[u8] {
    let stride = rb.width as usize * 4;
    &rb.pixels[y0 as usize * stride..y1 as usize * stride]
}

/// The characters of `LETTERS` from `first` on, wrapping round.
fn cycle(first: usize, count: usize) -> String {
    LETTERS.chars().cycle().skip(first).take(count).collect()
}

/// The label's span never changes, the counter's does on every frame, the
/// one the atlas fills on included.
#[test]
fn text_cycling_past_the_atlas_matches_a_fresh_pass_on_every_frame() {
    let test = "text_cycling_past_the_atlas_matches_a_fresh_pass_on_every_frame";
    if gpu_or_skip(test).is_none() {
        return;
    }
    for worker in [false, true] {
        let mut rig = small_rig(worker);
        let (mut moved_label, mut last_label) = (0, Vec::new());
        for frame in 0..70 {
            // Close to the limit, and past the free room in one piece.
            let size = 16.0 + (frame * 3 % 5) as f32;
            let layers = [
                over(WHITE, [wide("LABEL", 12.0, 16.0, 20.0)]),
                layer(vec![
                    Item::Text(wide("Qty", 150.0, 16.0, 26.0)),
                    Item::Panel([0.0, 60.0, 256.0, 196.0], WHITE),
                    Item::Text(wide(&cycle(frame * 7, 10), 12.0, 80.0, size)),
                    Item::Text(wide(&cycle(frame * 7 + 10, 10), 12.0, 140.0, size)),
                    Item::Text(wide(&cycle(frame * 7 + 20, 6), 12.0, 200.0, size)),
                ]),
            ];
            let shown = rig.frame(&layers);
            let what = format!("worker {worker} frame {frame}");
            assert_eq!(denied(&mut rig), 0, "{what}: the live set fits");
            assert_fresh(&rig, &shown.pixels, &layers, &what);
            let label = rig.text().shadow_origins_for_test(0, 0);
            if frame > 0 && !shown.stats.trimmed {
                assert_eq!(shown.stats.spans_prepared, 1, "{what}");
                moved_label += usize::from(label != last_label);
            }
            last_label = label;
        }
        let effort = effort(&mut rig);
        assert!(effort.evictions > 5, "{effort:?}");
        assert!(moved_label > 0, "the label's masks never moved");
        let mut sizes = atlas_bytes(&rig);
        sizes.dedup();
        assert_eq!(sizes, [256 * 256 * 2], "the atlas grew");
    }
}

/// One entry per atlas on the device, the fresh passes' included.
fn atlas_bytes(rig: &Rig) -> Vec<u64> {
    let rows = rig.ctx.device.ledger().snapshot().rows;
    rows.iter()
        .filter(|row| row.row.label.as_deref() == Some("UI Text Shadow Atlas"))
        .map(|row| row.row.bytes)
        .collect()
}

/// A screen past the atlas: a label, a crowd of letters, and a counter below.
fn crowd(rows: usize, counter: &str, counter_x: f32) -> [UiDrawData; 3] {
    let crowd =
        (0..rows).map(|row| wide(&cycle(row * 10, 10), 8.0, 50.0 + 34.0 * row as f32, 20.0));
    [
        over(WHITE, [wide("LABEL", 8.0, 12.0, 20.0)]),
        layer(crowd.map(Item::Text).collect()),
        layer(vec![Item::Text(wide(counter, counter_x, 222.0, 20.0))]),
    ]
}

#[test]
fn a_shortage_holds_still_and_ends_on_the_frame_the_text_fits() {
    let test = "a_shortage_holds_still_and_ends_on_the_frame_the_text_fits";
    if gpu_or_skip(test).is_none() {
        return;
    }
    for worker in [false, true] {
        let log = LogCapture::start();
        let mut rig = small_rig(worker);
        let full = rig.frame(&crowd(5, "AB", 8.0));
        let missing = denied(&mut rig);
        assert!(missing > 0 && full.stats.shadow_masks_built > 20);
        let first = effort(&mut rig);
        assert_eq!((first.trials, first.repacks), (1, 0));
        let others = rows(&full.pixels, 0, 210).to_vec();

        for step in 1..12 {
            let moving = rig.frame(&crowd(5, "AB", 8.0 + 3.3 * step as f32));
            assert_eq!(moving.stats.shadow_masks_built, 0, "moving {step}");
            assert_eq!(effort(&mut rig), first, "moving {step}");
            assert_eq!(rig.text().shadows_for_test().tally_for_test().drawn(), 0);
            assert!(rows(&moving.pixels, 0, 210) == others, "moving {step}");
        }
        for (step, digit) in "xyz0123456789xyz".chars().enumerate() {
            let counting = rig.frame(&crowd(5, &digit.to_string(), 8.0));
            let built = counting.stats.shadow_masks_built;
            assert!(built <= 1, "counting {step} built {built}");
            assert!(denied(&mut rig) >= missing, "counting {step}");
            assert!(rows(&counting.pixels, 0, 210) == others, "count {step}");
        }
        assert_eq!(effort(&mut rig).repacks, 0);

        let fits = crowd(2, "7", 8.0);
        let back = rig.frame(&fits);
        assert_eq!(denied(&mut rig), 0);
        assert_fresh(&rig, &back.pixels, &fits, "the frame it fits");
        log.assert_logged_once(log::Level::Warn, SHORTAGE);
    }
}

#[test]
fn a_shortage_draws_every_letter_as_it_draws_with_no_shadow() {
    let test = "a_shortage_draws_every_letter_as_it_draws_with_no_shadow";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = small_rig(true);
    // Black letters over red shadows, so a letter's own pixels stand out.
    let style = |shadow| {
        let mut layers = Vec::new();
        for (row, y) in [20.0, 70.0, 120.0, 170.0, 220.0].into_iter().enumerate() {
            let line = UiText {
                shadow,
                color: [0, 0, 0, 255],
                ..text(&cycle(row * 10, 10), [8.0, y], 20.0)
            };
            layers.push(if row == 0 {
                over(WHITE, [line])
            } else {
                layer(vec![Item::Text(line)])
            });
        }
        layers
    };
    let red = UiTextShadow {
        color: [1.0, 0.0, 0.0, 1.0],
        ..WIDE
    };
    let ink = |rb: &Readback| -> Vec<usize> {
        let pixels = rb.pixels.as_chunks::<4>().0.iter().enumerate();
        pixels
            .filter(|(_, p)| **p == [0, 0, 0, 255])
            .map(|(at, _)| at)
            .collect()
    };
    let plain = ink(&rig.frame(&style(None)).pixels);
    let crowded = rig.frame(&style(Some(red)));
    assert!(denied(&mut rig) > 0 && crowded.stats.shadow_masks_built > 0);
    assert!(!plain.is_empty());
    assert_eq!(ink(&crowded.pixels), plain);
}

/// A screen whose live set crosses the limit every few frames.
#[test]
fn text_that_hovers_at_the_limit_warns_once_until_it_has_long_fit() {
    let test = "text_that_hovers_at_the_limit_warns_once_until_it_has_long_fit";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = small_rig(false);
    let log = LogCapture::start();
    let mut crossings = 0;
    for step in 0..12 {
        let layers = crowd(if step % 3 == 0 { 5 } else { 2 }, "7", 8.0);
        let shown = rig.frame(&layers);
        if step % 3 == 0 {
            assert!(denied(&mut rig) > 0);
            crossings += 1;
        } else {
            assert_eq!(denied(&mut rig), 0);
            assert_fresh(&rig, &shown.pixels, &layers, &format!("frame {step}"));
        }
    }
    assert_eq!(crossings, 4);
    log.assert_logged_once(log::Level::Warn, SHORTAGE);

    for _ in 0..super::SHORTAGE_COOLDOWN {
        rig.frame(&crowd(1, "7", 8.0));
    }
    log.clear();
    rig.frame(&crowd(5, "7", 8.0));
    log.assert_logged_once(log::Level::Warn, SHORTAGE);
}

#[test]
fn a_letter_larger_than_the_atlas_leaves_the_others_their_shadows() {
    let test = "a_letter_larger_than_the_atlas_leaves_the_others_their_shadows";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = small_rig(false);
    let log = LogCapture::start();
    let screen = |ammo: &str, x: f32| {
        [
            over(WHITE, [wide("W", 0.0, 0.0, 248.0)]),
            layer(vec![Item::Text(shadowed(ammo, x, 220.0))]),
        ]
    };
    let layers = screen("AMMO", 20.0);
    let shown = rig.frame(&layers);
    assert!(!shown.stats.atlas_full_recovered, "every letter draws");
    assert_eq!(denied(&mut rig), 1);
    assert_eq!(shown.stats.shadow_masks_built, 3, "A, M and O");
    let mut last = shown;
    let mut layers = layers;
    for step in 1..6 {
        layers = screen("AMMO", 20.0 + 7.0 * step as f32);
        last = rig.frame(&layers);
        assert_eq!(last.stats.shadow_masks_built, 0);
    }
    assert_eq!(
        effort(&mut rig),
        Effort::default(),
        "nothing waits for room"
    );
    log.assert_logged_once(log::Level::Warn, SHORTAGE);
    drop(log);
    assert_fresh(&rig, &last.pixels, &layers, "after moving");
}

/// The dash stays on screen, too long for the atlas, while a crowd comes.
#[test]
fn a_letter_larger_than_the_atlas_hides_no_later_shortage() {
    let test = "a_letter_larger_than_the_atlas_hides_no_later_shortage";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = small_rig(false);
    let log = LogCapture::start();
    let dash = layer(vec![Item::Text(wide("\u{2014}", 0.0, 0.0, 236.0))]);
    let screen = |rows| [vec![dash.clone()], crowd(rows, "7", 8.0).to_vec()].concat();
    rig.frame(&screen(1));
    assert_eq!(denied(&mut rig), 1);
    log.assert_logged_once(log::Level::Warn, SHORTAGE);
    log.clear();
    rig.frame(&screen(1));
    log.assert_not_logged(log::Level::Warn, SHORTAGE);

    for _ in 0..3 {
        rig.frame(&screen(5));
        assert!(denied(&mut rig) > 1);
    }
    log.assert_logged_once(log::Level::Warn, SHORTAGE);
}

/// With room for the menu's masks to stay, without, and past the limit.
#[test]
fn a_menu_that_returns_rebuilds_only_what_it_lost() {
    let test = "a_menu_that_returns_rebuilds_only_what_it_lost";
    if gpu_or_skip(test).is_none() {
        return;
    }
    for worker in [false, true] {
        let mut rig = small_rig(worker);
        let hud = over(WHITE, [wide("HP 7", 8.0, 12.0, 20.0)]);
        let menu = layer(vec![Item::Text(wide("RESUME QUIT", 8.0, 60.0, 20.0))]);
        let other = |rows: usize| {
            let lines = (0..rows).map(|row| {
                let y = 100.0 + 36.0 * row as f32;
                Item::Text(wide(&cycle(26 + row * 10, 10), 8.0, y, 21.0))
            });
            layer(lines.collect())
        };
        let open = [hud.clone(), menu.clone()];
        let first = rig.frame(&open);
        // HP7, RESUMQIT.
        assert_eq!(first.stats.shadow_masks_built, 11);

        rig.frame(std::slice::from_ref(&hud));
        let kept = rig.frame(&open);
        assert_eq!(kept.stats.shadow_masks_built, 0, "it lost none");
        assert_close(&kept.pixels, &first.pixels, 0, "it lost none");

        rig.frame(&[hud.clone(), other(3)]);
        assert_eq!(effort(&mut rig).evictions, 1, "the menu's masks went");
        let back = rig.frame(&open);
        assert_eq!(back.stats.shadow_masks_built, 8, "it lost all");
        assert_fresh(&rig, &back.pixels, &open, "it lost all");

        // Past the limit without it, then with it.
        let away = [hud.clone(), other(4)];
        rig.frame(&away);
        let short = denied(&mut rig);
        assert!(short > 0);
        let shared = [hud.clone(), other(4), menu.clone()];
        let back = rig.frame(&shared);
        let built = back.stats.shadow_masks_built as usize;
        assert_eq!(denied(&mut rig), short + 8 - built, "its own or none");
        let still = rig.frame(&shared);
        assert_eq!(still.stats, TextPrepareStats::default());
        let alone = rig.frame(&open);
        assert_eq!(denied(&mut rig), 0);
        assert_eq!(alone.stats.shadow_masks_built, 8);
        assert_fresh(&rig, &alone.pixels, &open, "on the frame it fits");
    }
}

/// The span's text never changes: a crowd below it takes the room of
/// its letters, then of its masks.
#[test]
fn a_span_that_fails_gives_up_its_masks_and_returns_with_new_ones() {
    let test = "a_span_that_fails_gives_up_its_masks_and_returns_with_new_ones";
    if gpu_or_skip(test).is_none() {
        return;
    }
    // One span per letter, so those that fit the letter atlas draw.
    let crowd = |letters: &str| {
        let spans = letters.chars().enumerate().flat_map(|(at, letter)| {
            let (x, y) = (10 + at % 4 * 60, at / 4 * 60);
            let letter = wide(&letter.to_string(), x as f32, y as f32, 70.0);
            [Item::Text(letter), Item::Panel([0.0; 4], WHITE)]
        });
        layer(spans.collect())
    };
    let title = wide("ABC", 4.0, 90.0, 80.0);
    let bare = UiText {
        shadow: None,
        ..title.clone()
    };
    let screen = |letters, title: &UiText| {
        let title = layer(vec![Item::Text(title.clone())]);
        [over(WHITE, []), crowd(letters), title]
    };
    let crowded = "GHKMNOPQRSUVWXYZ";

    let mut rig = small_rig(true);
    let mut without = small_rig(true);
    let first = rig.frame(&screen("x", &title));
    assert_eq!(first.stats.shadow_masks_built, 4);
    without.frame(&screen("x", &bare));
    for frame in 0..3 {
        let failed = rig.frame(&screen(crowded, &title));
        assert_eq!(failed.stats.atlas_full_recovered, frame == 0);
        assert!(!rig.text().drawable_for_test(2, 0), "the title fails");
        let control = without.frame(&screen(crowded, &bare));
        assert!(!without.text().drawable_for_test(2, 0));
        assert_close(&failed.pixels, &control.pixels, 1, "it draws no shadow");
    }
    assert!(effort(&mut rig).evictions > 0, "its masks went");

    let calm = screen("x", &title);
    let back = rig.frame(&calm);
    assert_eq!(rig.text().shapes_for_test(2, 0), 0);
    assert_eq!(back.stats.shadow_masks_built, 4);
    assert_fresh(&rig, &back.pixels, &calm, "letters and shadows return");
}

#[test]
fn outlines_of_two_widths_share_a_letter_and_settle_in_any_order() {
    let test = "outlines_of_two_widths_share_a_letter_and_settle_in_any_order";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let narrow = shadowed("B8", 20.0, 40.0);
    let broad = wide("B8", 120.0, 40.0, 24.0);
    // Each mask's channel sizes, narrowest first.
    let built = |rig: &mut Rig| {
        let builder = &rig.text().shadows_for_test().builder;
        let mut sizes = builder.last_channel_sizes();
        sizes.sort_unstable();
        sizes
    };
    let mut alone = small_rig(false);
    alone.frame(&[over(WHITE, [narrow.clone()])]);
    let narrow_alone = built(&mut alone);

    let both = |texts: [&UiText; 2]| [over(WHITE, texts.map(UiText::clone))];
    for (name, frames) in [
        ("narrow first", vec![both([&narrow, &broad])]),
        ("wide first", vec![both([&broad, &narrow])]),
        (
            "wide later",
            vec![[over(WHITE, [narrow.clone()])], both([&narrow, &broad])],
        ),
    ] {
        let mut rig = small_rig(false);
        let mut masks = Vec::new();
        for layers in &frames {
            let shown = rig.frame(layers);
            assert_fresh(&rig, &shown.pixels, layers, name);
            masks.extend(built(&mut rig));
        }
        masks.sort_unstable();
        assert_eq!(masks.len(), 4, "{name}");
        assert_eq!(masks[..2], narrow_alone, "{name}: the narrow masks");
        let settled = rig.frame(frames.last().expect("a frame"));
        assert_eq!(settled.stats, TextPrepareStats::default(), "{name}");
    }
}

#[test]
fn a_new_mask_covers_whatever_its_tile_held_before() {
    let test = "a_new_mask_covers_whatever_its_tile_held_before";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = small_rig(false);
    // Solid letters leave the whole atlas dark.
    let solid = |content| over(WHITE, [wide(content, 8.0, 20.0, 100.0)]);
    for content in ["MW", "BH", "EK", "NR", "DU", "GQ", "WM"] {
        rig.frame(&[solid(content)]);
    }
    let evicted = effort(&mut rig).evictions;
    assert!(evicted > 0);
    let thin = UiTextShadow {
        outline: 2.0,
        blur: 14.0,
        ..SHADOW
    };
    for row in 0..5 {
        let line = UiText {
            shadow: Some(thin),
            ..text(&cycle(row * 11, 11), [8.0, 30.0 + 30.0 * row as f32], 20.0)
        };
        let layers = [over(WHITE, [line])];
        let shown = rig.frame(&layers);
        assert_fresh(&rig, &shown.pixels, &layers, &format!("row {row}"));
    }
    assert!(effort(&mut rig).evictions > evicted);
}

/// Past the limit and within it, a frame with nothing new does nothing.
#[test]
fn a_settled_screen_walks_no_letter_and_packs_nothing() {
    let test = "a_settled_screen_walks_no_letter_and_packs_nothing";
    if gpu_or_skip(test).is_none() {
        return;
    }
    for rows in [2, 5] {
        let mut rig = small_rig(true);
        let first = rig.frame(&crowd(rows, "42", 8.0));
        assert_eq!(denied(&mut rig) > 0, rows == 5);
        let walked = rig.text().shadows_for_test().spans_walked_for_test();
        let spent = effort(&mut rig);
        for _ in 0..10 {
            let settled = rig.frame(&crowd(rows, "42", 8.0));
            assert_eq!(settled.stats, TextPrepareStats::default());
            assert_close(&settled.pixels, &first.pixels, 0, "settled");
        }
        let shadows = rig.text().shadows_for_test();
        assert_eq!(shadows.spans_walked_for_test(), walked);
        assert_eq!(shadows.tally_for_test().drawn(), 0);
        assert_eq!(effort(&mut rig), spent);
    }
}

#[test]
fn shadow_memory_reads_under_ui_and_follows_growth() {
    let test = "shadow_memory_reads_under_ui_and_follows_growth";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = small_rig(false);
    // The largest of each thing the shadows hold, all of it under UI.
    let held = |rig: &Rig| {
        let mut bytes = std::collections::BTreeMap::new();
        for row in rig.ctx.device.ledger().snapshot().rows {
            let Some(label) = row.row.label.filter(|l| l.contains("Text Shadow")) else {
                continue;
            };
            assert_eq!(row.row.family, Family::Ui, "{label}");
            let largest = bytes.entry(label.to_string()).or_insert(0);
            *largest = row.row.bytes.max(*largest);
        }
        bytes
    };
    rig.frame(&[over(WHITE, [shadowed("A", 8.0, 12.0)])]);
    let small = held(&rig);
    assert_eq!(
        small.keys().collect::<Vec<_>>(),
        [
            "UI Text Shadow Atlas",
            "UI Text Shadow Coverage Buffer",
            "UI Text Shadow Coverage Scratch",
            "UI Text Shadow Horizontal Scratch",
            "UI Text Shadow Instance Buffer",
            "UI Text Shadow Tile Buffer",
        ]
    );
    assert_eq!(small["UI Text Shadow Atlas"], 256 * 256 * 2);

    let line = shadowed(&cycle(0, 40), 8.0, 12.0);
    rig.frame(&[over(WHITE, [line])]);
    let grown = held(&rig);
    for label in ["Coverage Buffer", "Instance Buffer", "Tile Buffer"] {
        let label = format!("UI Text Shadow {label}");
        assert!(grown[&label] > small[&label], "{label} grew");
    }
    assert_eq!(grown["UI Text Shadow Atlas"], small["UI Text Shadow Atlas"]);
}

/// Texts come, move, change and go over many frames, a fixed seed choosing.
/// While they fit, each frame is a fresh pass's; while they do not, whatever
/// stays keeps its shadow or its lack of one.
#[test]
fn random_screens_match_a_fresh_pass_whenever_they_fit() {
    let test = "random_screens_match_a_fresh_pass_whenever_they_fit";
    if gpu_or_skip(test).is_none() {
        return;
    }
    #[derive(Clone, PartialEq)]
    struct Line {
        first: usize,
        count: usize,
        x: f32,
        size: f32,
        shadow: UiTextShadow,
    }
    for worker in [false, true] {
        let mut seed = 0x2545_f491_4f6c_dd1du64 + u64::from(worker);
        let mut random = |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as usize
        };
        let mut rig = small_rig(worker);
        let mut lines: [Option<Line>; 5] = Default::default();
        let mut last: Option<Readback> = None;
        let (mut whole, mut short) = (0, 0);
        for frame in 0..160 {
            let mut touched = [false; 5];
            for (line, touched) in lines.iter_mut().zip(&mut touched) {
                let next = match random(9) {
                    0 => None,
                    1 | 2 => Some(Line {
                        first: random(LETTERS.len()),
                        count: 1 + random(20),
                        x: 10.0,
                        size: [14.0, 15.0, 16.0, 18.0][random(4)],
                        shadow: [SHADOW, WIDE][random(3).min(1)],
                    }),
                    3 => line.clone().map(|line| Line {
                        x: 10.0 + random(80) as f32 / 16.0,
                        ..line
                    }),
                    _ => continue,
                };
                *touched = next != *line;
                *line = next;
            }
            let layers: Vec<UiDrawData> = std::iter::once(over(WHITE, []))
                .chain(lines.iter().enumerate().map(|(row, line)| {
                    let line = line.iter().map(|line| UiText {
                        shadow: Some(line.shadow),
                        ..text(
                            &cycle(line.first, line.count),
                            [line.x, 16.0 + 50.0 * row as f32],
                            line.size,
                        )
                    });
                    layer(line.map(Item::Text).collect())
                }))
                .collect();
            let shown = rig.frame(&layers);
            let what = format!("worker {worker} frame {frame}");
            if denied(&mut rig) == 0 {
                whole += 1;
                assert_fresh(&rig, &shown.pixels, &layers, &what);
            } else {
                short += 1;
                if let Some(last) = &last {
                    for (row, _) in touched.iter().enumerate().filter(|(_, t)| !**t) {
                        let y = 2 + 50 * row as u32;
                        let same = rows(&shown.pixels, y, y + 48) == rows(last, y, y + 48);
                        assert!(same, "{what}: line {row} changed");
                    }
                }
            }
            last = Some(shown.pixels);
        }
        assert!(whole > 20 && short > 20, "{whole} whole, {short} short");
        let effort = effort(&mut rig);
        assert!(effort.repacks > 0 && effort.evictions > 0, "{effort:?}");
    }
}
