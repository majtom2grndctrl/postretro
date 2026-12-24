// Headless tests for drawing shadow letters off the frame thread: who draws a
// letter never shows, and the frame never depends on the worker. A handshake,
// never timing, fixes how far the worker is when the frame thread goes on. One
// test lets both threads run free, and asserts nothing of who drew what.
// See: context/lib/ui.md §5

use std::path::Path;

use postretro_scripting_core::data_descriptors::FontFamilyFiles;
use postretro_test_log_capture::LogCapture;
use postretro_ui::text::{FaceRequest, build_embedded_font_system};
use postretro_ui::tree::UiDrawData;
use postretro_ui::{UiText, UiTextShadow};

use super::worker::RasterWorker;
use crate::render::gpu_test_harness::gpu_or_skip;
use crate::render::ui::text_test_fixtures::{
    Item, Rig, SHADOW, WHITE, assert_close, darkest, layer, over, pinned_atlas_rig, shadowed, text,
};

fn worker(rig: &mut Rig) -> &mut RasterWorker {
    rig.text().shadows_for_test().new_letters.worker_mut()
}

fn use_worker(rig: &mut Rig, on: bool) {
    rig.text().shadows_for_test().use_worker_for_test(on);
}

/// `(batches sent so far, letters the frame thread drew, letters the worker
/// drew)`, the last two for the last frame.
fn tally(rig: &mut Rig) -> (usize, usize, usize) {
    let tally = rig.text().shadows_for_test().tally_for_test();
    (tally.batches, tally.by_frame, tally.by_worker)
}

/// Two styles over two spans, with repeated letters and spaces. No two values
/// of `first` share a letter.
fn screen(first: char) -> [UiDrawData; 2] {
    let letters: Vec<char> = (first..).take(9).collect();
    let line: String = letters.iter().chain(&letters[..3]).collect();
    let spaced = format!("{} {} {}", letters[0], letters[4], letters[8]);
    let wide = UiTextShadow {
        outline: 5.0,
        blur: 30.0,
        ..SHADOW
    };
    [
        over(WHITE, [shadowed(&line, 20.3, 30.0)]),
        layer(vec![Item::Text(UiText {
            shadow: Some(wide),
            ..text(&spaced, [20.0, 90.0], 40.0)
        })]),
    ]
}

/// Nine letters in the first style and three in the second. The first screen's
/// space is one more.
const SCREEN_LETTERS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Worker {
    Off,
    /// Draws every letter.
    First,
    /// Stopped inside the first letter from the first frame to the last.
    Stuck,
    /// Panics inside the first frame's first letter.
    Dies,
}

#[test]
fn who_draws_a_letter_changes_neither_its_mask_nor_its_place() {
    let test = "who_draws_a_letter_changes_neither_its_mask_nor_its_place";
    let mut expected = Vec::new();
    for mode in [Worker::Off, Worker::First, Worker::Stuck, Worker::Dies] {
        let Some(ctx) = gpu_or_skip(test) else {
            return;
        };
        let mut rig = Rig::new(ctx);
        use_worker(&mut rig, mode != Worker::Off);
        let release = match mode {
            Worker::Off => None,
            Worker::First => {
                worker(&mut rig).finish_every_batch();
                None
            }
            Worker::Stuck => Some(worker(&mut rig).hold_next_letter(false)),
            Worker::Dies => {
                drop(worker(&mut rig).hold_next_letter(true));
                None
            }
        };
        let log = LogCapture::start();
        for (index, first) in ['A', 'a', '0'].into_iter().enumerate() {
            let frame = rig.frame(&screen(first));
            let (_, by_frame, by_worker) = tally(&mut rig);
            let new = SCREEN_LETTERS + usize::from(index == 0);
            let split = if mode == Worker::First {
                (0, new)
            } else {
                (new, 0)
            };
            assert_eq!((by_frame, by_worker), split, "{mode:?} frame {index}");
            let (coverage, tiles) = rig.text().shadows_for_test().builder.last_build();
            let build = (coverage.to_vec(), tiles.to_vec());
            match mode {
                Worker::Off => expected.push((build, frame.pixels)),
                _ => {
                    let (inline, pixels) = &expected[index];
                    assert!(build.0 == inline.0, "{mode:?} frame {index}: coverage");
                    assert!(build.1 == inline.1, "{mode:?} frame {index}: tiles");
                    assert_close(&frame.pixels, pixels, 0, "pixels");
                }
            }
            if mode == Worker::Dies && index == 0 {
                worker(&mut rig).wait_for_end();
            }
        }
        let ended = "text shadow raster thread ended";
        if mode == Worker::Dies {
            log.assert_logged_once(log::Level::Warn, ended);
        } else {
            log.assert_not_logged(log::Level::Warn, ended);
        }
        // Dropping the pass waits for no worker, a stuck one included.
        drop(rig);
        drop(release);
    }
}

#[test]
fn a_batch_the_two_threads_share_draws_as_the_frame_thread_alone_does() {
    let test = "a_batch_the_two_threads_share_draws_as_the_frame_thread_alone_does";
    let (Some(shared), Some(alone)) = (gpu_or_skip(test), gpu_or_skip(test)) else {
        return;
    };
    let (mut shared, mut alone) = (Rig::new(shared), Rig::new(alone));
    use_worker(&mut shared, true);
    use_worker(&mut alone, false);
    for batch in 0..40 {
        // Every size makes all of these letters new.
        let size = 14.0 + 0.25 * batch as f32;
        let row = |content, y| UiText {
            shadow: Some(SHADOW),
            ..text(content, [6.0, y], size)
        };
        let layers = [over(
            WHITE,
            [row("ABCDEFGHIJKLM", 20.0), row("nopqrstuvwxyz", 60.0)],
        )];
        let [together, inline] = [&mut shared, &mut alone].map(|rig| {
            let pixels = rig.frame(&layers).pixels;
            let (coverage, tiles) = rig.text().shadows_for_test().builder.last_build();
            (coverage.to_vec(), tiles.to_vec(), pixels)
        });
        assert_eq!(tally(&mut shared).0, batch + 1, "one batch a frame");
        assert!(together.0 == inline.0, "batch {batch}: coverage");
        assert!(together.1 == inline.1, "batch {batch}: tiles");
        assert_close(&together.2, &inline.2, 0, "pixels");
    }
}

#[test]
fn a_dropped_worker_ends_once_the_letter_in_hand_is_done() {
    let test = "a_dropped_worker_ends_once_the_letter_in_hand_is_done";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(ctx);
    use_worker(&mut rig, true);
    let release = worker(&mut rig).hold_next_letter(false);
    rig.frame(&screen('A'));
    let letters = &mut rig.text().shadows_for_test().new_letters;
    let thread = letters.take_worker().into_thread();
    assert!(!thread.is_finished());
    drop(release);
    thread.join().expect("the worker ran to its end");
}

#[test]
fn only_more_than_a_few_new_letters_wake_the_worker() {
    let Some(ctx) = gpu_or_skip("only_more_than_a_few_new_letters_wake_the_worker") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    use_worker(&mut rig, true);
    worker(&mut rig).finish_every_batch();
    let line = |content: &str| [over(WHITE, [shadowed(content, 10.0, 40.0)])];

    rig.frame(&line("ABCD"));
    assert_eq!(tally(&mut rig), (0, 4, 0));
    // Five new letters, each asked for twice.
    rig.frame(&line("ABCD EFGH EFGH"));
    assert_eq!(tally(&mut rig), (1, 0, 5), "E to H and the space");
    rig.frame(&line("HGFE DCBA"));
    assert_eq!(tally(&mut rig), (1, 0, 0), "every letter is known");
    rig.frame(&line("HGFE DCBA"));
    assert_eq!(tally(&mut rig), (1, 0, 0), "settled");
}

fn register_titles(rig: &mut Rig, file: &str) {
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/fonts/chakra-petch");
    let files = FontFamilyFiles::single(file);
    assert!(
        rig.font_system
            .register_mod_family(&fonts, "Titles", &files)
    );
}

#[test]
fn letters_after_a_font_reload_cast_the_new_face() {
    let Some(ctx) = gpu_or_skip("letters_after_a_font_reload_cast_the_new_face") else {
        return;
    };
    let title = [over(
        WHITE,
        [UiText {
            shadow: Some(SHADOW),
            ..UiText::new(
                "REACTOR 12",
                [10.0, 40.0],
                24.0,
                [255; 4],
                FaceRequest::regular("Titles"),
            )
        }],
    )];
    let mut rig = Rig::new(ctx);
    use_worker(&mut rig, true);
    worker(&mut rig).finish_every_batch();
    register_titles(&mut rig, "ChakraPetch-Regular.ttf");
    let before = rig.frame(&title);
    register_titles(&mut rig, "ChakraPetch-Bold.ttf");
    let after = rig.frame(&title);
    // R, E, A, C, T, O, 1, 2 and the space.
    assert_eq!(tally(&mut rig), (2, 0, 9));

    let mut fresh = Rig::new(gpu_or_skip("fresh pass").expect("the adapter opened above"));
    use_worker(&mut fresh, false);
    register_titles(&mut fresh, "ChakraPetch-Bold.ttf");
    let reference = fresh.frame(&title);
    // Tiles sit elsewhere in the fresh atlas, so filtering may round apart.
    assert_close(&after.pixels, &reference.pixels, 1, "the new face");
    let moved = before.pixels.pixels != after.pixels.pixels;
    assert!(moved, "the two faces draw alike, so the test shows nothing");
}

/// A face can join the session's fonts without a registration, so without
/// moving their generation. The worker does not have it.
#[test]
fn a_face_the_worker_lacks_still_casts_a_shadow() {
    let Some(ctx) = gpu_or_skip("a_face_the_worker_lacks_still_casts_a_shadow") else {
        return;
    };
    let mut rig = Rig::new(ctx);
    use_worker(&mut rig, true);
    worker(&mut rig).finish_every_batch();
    rig.font_system = build_embedded_font_system();
    rig.frame(&[over(WHITE, [shadowed("ABCDE", 10.0, 40.0)])]);
    assert_eq!(tally(&mut rig), (1, 0, 5));

    let generation = rig.font_system.generation();
    let bold =
        include_bytes!("../../../../../../content/dev/fonts/chakra-petch/ChakraPetch-Bold.ttf");
    let db = rig.font_system.cosmic_mut().db_mut();
    db.load_font_data(bold.to_vec());
    assert_eq!(rig.font_system.generation(), generation);

    let late = |shadow| {
        let mut line = UiText::new(
            "ABCDE",
            [10.0, 40.0],
            24.0,
            [255; 4],
            FaceRequest::regular("Chakra Petch"),
        );
        line.shadow = shadow;
        [over(WHITE, [line])]
    };
    let frame = rig.frame(&late(Some(SHADOW)));
    assert_eq!(tally(&mut rig), (2, 5, 0), "the worker cannot draw them");
    assert_eq!(frame.stats.shadow_masks_built, 5);
    assert!(darkest(&frame.pixels) < 128);
    assert_eq!(darkest(&rig.frame(&late(None)).pixels), 255);
}

/// The second span's letters never fit glyphon's atlas.
#[test]
fn a_failing_span_shapes_once_and_leaves_no_letter_behind() {
    let test = "a_failing_span_shapes_once_and_leaves_no_letter_behind";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = pinned_atlas_rig().expect("the adapter opened above");
    use_worker(&mut rig, true);
    worker(&mut rig).finish_every_batch();
    let fits = over(WHITE, [shadowed("ABCDEF", 10.0, 40.0)]);
    let fails = layer(vec![Item::Text(UiText {
        shadow: Some(SHADOW),
        ..text("GHIJKLW", [10.0, 100.0], 400.0)
    })]);
    let both = [fits.clone(), fails];

    let frame = rig.frame(&both);
    assert!(frame.stats.atlas_full_recovered, "both passes ran");
    let shapes = |rig: &mut Rig| [0, 1].map(|layer| rig.text().shapes_for_test(layer, 0));
    assert_eq!(shapes(&mut rig), [1, 1]);
    assert_eq!(frame.stats.shadow_masks_built, 6);
    assert_eq!(tally(&mut rig).0, 1);

    let mut alone = pinned_atlas_rig().expect("the adapter opened above");
    let only = alone.frame(&[fits]);
    assert_close(&frame.pixels, &only.pixels, 0, "the failing span shows");

    let retry = rig.frame(&both);
    assert_eq!(retry.stats.spans_prepared, 1, "the failed span retries");
    assert_eq!(shapes(&mut rig), [0, 0]);
    assert_eq!(tally(&mut rig), (1, 0, 0), "and sends nothing");
    assert_close(&retry.pixels, &only.pixels, 0, "retry");
}

/// A span fails beside a crowding one, and fits once that one shrinks. Its own
/// inputs never change, so it is not shaped again.
#[test]
fn a_failed_span_that_fits_again_returns_with_its_shadow() {
    let test = "a_failed_span_that_fits_again_returns_with_its_shadow";
    if gpu_or_skip(test).is_none() {
        return;
    }
    let mut rig = pinned_atlas_rig().expect("the adapter opened above");
    let beside = |rows: [&str; 2], size: f32| {
        [
            over(
                WHITE,
                [
                    text(rows[0], [4.0, 0.0], size),
                    text(rows[1], [4.0, 100.0], size),
                ],
            ),
            layer(vec![Item::Text(UiText {
                shadow: Some(SHADOW),
                ..text("ABCDEF", [4.0, 4.0], 60.0)
            })]),
        ]
    };
    let crowded = rig.frame(&beside(["HN", "UD"], 150.0));
    assert!(crowded.stats.atlas_full_recovered);
    assert_eq!(darkest(&crowded.pixels), 255);

    let roomy = beside(["x", "y"], 24.0);
    let back = rig.frame(&roomy);
    assert_eq!(rig.text().shapes_for_test(1, 0), 0);
    assert_eq!(back.stats.shadow_masks_built, 6);
    let mut fresh = pinned_atlas_rig().expect("the adapter opened above");
    let reference = fresh.frame(&roomy);
    assert_close(&back.pixels, &reference.pixels, 0, "back");
}
