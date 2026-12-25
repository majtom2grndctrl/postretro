// Snapped text: large letters sit whole pixels apart, so each is stored once.
// Self-skips when no GPU adapter is present.
//
// See: context/lib/ui.md §1

use std::collections::HashSet;

use super::text_test_fixtures::{HUD_SIZE, Item, Rig, Screen, layer};
use crate::render::gpu_test_harness::gpu_or_skip;

const UHD: [u32; 2] = [3840, 2160];

#[test]
fn a_4k_screen_of_snapped_text_stores_each_letter_once_per_size() {
    let test = "a_4k_screen_of_snapped_text_stores_each_letter_once_per_size";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(ctx);
    rig.size = UHD;
    let screen = |size| {
        let texts = Screen::Tracker1000.texts(size, 0, None);
        layer(texts.into_iter().map(Item::Text).collect())
    };

    rig.frame(&[screen(HUD_SIZE)]);
    let stored = rig.text().stored_letters_for_test();
    let letters: HashSet<_> = stored.iter().map(|key| key.glyph_id).collect();
    assert_eq!(letters.len(), 94, "the screen shows every printable letter");
    assert_eq!(stored.len(), letters.len());

    rig.frame(&[screen(HUD_SIZE), screen(HUD_SIZE - 6.0)]);
    let stored = rig.text().stored_letters_for_test();
    assert_eq!(stored.len(), 2 * letters.len(), "a second size");
}
