// Snapped text: large letters sit whole pixels apart, so each is stored once.
// Self-skips when no GPU adapter is present.
//
// See: context/lib/ui.md §1

use std::collections::HashSet;

use glyphon::cosmic_text::PhysicalGlyph;
use postretro_scripting_core::data_descriptors::{
    PresentationTemplate, PresentationTemplateFade, PresentationTemplateMotion,
    PresentationTemplateSpawnScatter,
};
use postretro_ui::descriptor::Widget;
use postretro_ui::layout::Anchor;
use postretro_ui::theme::UiTheme;

use super::text_test_fixtures::{
    HUD_SIZE, Item, Rig, Screen, differing_pixels, hud_entry, layer, text_widget,
};
use super::tree::{ImageSizes, TweenClock, UiDrawData};
use crate::render::PresentationDrawInput;
use crate::render::gpu_test_harness::gpu_or_skip;

const UHD: [u32; 2] = [3840, 2160];
/// A UI scale of 1, so logical sizes are device sizes.
const REFERENCE: [u32; 2] = [1280, 720];

/// Every letter image the last frame drew from.
fn stored_letters(rig: &mut Rig) -> HashSet<glyphon::CacheKey> {
    let drawn = rig.text().drawn_letters_for_test();
    drawn.iter().map(|letter| letter.cache_key).collect()
}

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
    let stored = stored_letters(&mut rig);
    let letters: HashSet<_> = stored.iter().map(|key| key.glyph_id).collect();
    assert_eq!(letters.len(), 94, "the screen shows every printable letter");
    assert_eq!(stored.len(), letters.len());

    rig.frame(&[screen(HUD_SIZE), screen(HUD_SIZE - 6.0)]);
    let stored = stored_letters(&mut rig);
    assert_eq!(stored.len(), 2 * letters.len(), "a second size");
}

/// `root` as a world-anchored template whose anchor projects to `anchor`.
fn lay_out_at(rig: &mut Rig, root: Widget, anchor: [f32; 2]) -> UiDrawData {
    let template = PresentationTemplate {
        id: "damage".into(),
        root,
        lifetime_ms: 1,
        motion: PresentationTemplateMotion {
            rise: 0.0,
            easing: Default::default(),
        },
        fade: PresentationTemplateFade { start_ms: 1 },
        spawn_scatter: PresentationTemplateSpawnScatter { radius: 0.0 },
        world_anchor: None,
    };
    rig.pass.replace_presentation_templates(vec![template]);
    let input = PresentationDrawInput {
        instance_id: 1,
        template: "damage".into(),
        facts: Default::default(),
        anchor,
        opacity: 1.0,
        visible: true,
    };
    rig.pass.layout_presentation_inputs(
        &mut rig.font_system,
        &[input],
        rig.size,
        &ImageSizes::new(),
        0,
        &UiTheme::engine_default(),
        0,
        TweenClock::easing(0.0),
    )
}

/// The reference draws the same texts with snapping off, as before the change.
#[test]
fn text_below_the_threshold_draws_unsnapped_and_text_at_it_does_not() {
    let test = "text_below_the_threshold_draws_unsnapped_and_text_at_it_does_not";
    let (Some(ctx), Some(reference)) = (gpu_or_skip(test), gpu_or_skip(test)) else {
        return;
    };
    let (mut rig, mut unsnapped) = (Rig::new(ctx), Rig::new(reference));
    unsnapped.text().shape_unsnapped_for_test();
    rig.size = REFERENCE;
    unsnapped.size = REFERENCE;

    for (size, snapped) in [(31.9, false), (32.0, true)] {
        let line = || Widget::Text(text_widget("Reactor core 11:47", size));
        let entry = hud_entry(Anchor::TopLeft, [40.0, 40.0], line());
        let tree = rig.lay_out(&entry, &UiTheme::engine_default(), 0);
        let template = lay_out_at(&mut rig, line(), [100.3, 200.0]);
        assert_ne!(template.texts[0].position[0].fract(), 0.0);
        for (what, draw) in [("tree", tree), ("world-anchored template", template)] {
            let drawn = rig.frame(std::slice::from_ref(&draw)).pixels;
            let expected = unsnapped.frame(&[draw]).pixels;
            let differing = differing_pixels(&drawn, &expected);
            assert_eq!(differing > 0, snapped, "{what} at {size}: {differing} px");
        }
    }
}

#[test]
fn a_drifting_world_anchored_line_draws_each_letter_from_one_image_a_frame() {
    let test = "a_drifting_world_anchored_line_draws_each_letter_from_one_image_a_frame";
    let Some(ctx) = gpu_or_skip(test) else {
        return;
    };
    let mut rig = Rig::new(ctx);
    rig.size = REFERENCE;
    // White, so the shadow shows.
    rig.clear = wgpu::Color::WHITE;

    let mut over_the_drift = HashSet::new();
    let mut last = None;
    for step in 0..16u16 {
        // Half a step in, clear of the edges where a letter changes image.
        let drift = (f32::from(step) + 0.5) / 16.0;
        let root = Widget::Text(text_widget("DATA ADDED 1101", 32.0));
        let draw = lay_out_at(&mut rig, root, [100.0 + drift, 200.0]);
        assert!(draw.texts[0].shadow.is_some(), "the theme casts a shadow");
        let pixels = rig.frame(&[draw]).pixels;

        let stored = stored_letters(&mut rig);
        let letters: HashSet<_> = stored.iter().map(|key| key.glyph_id).collect();
        assert_eq!(stored.len(), letters.len(), "step {step}");
        over_the_drift.extend(stored);

        // Letters and shadows step together, a quarter pixel at a time.
        let quarter = (drift * 4.0).round();
        if let Some((last_quarter, last_pixels)) = &last {
            let moved = differing_pixels(last_pixels, &pixels) > 0;
            assert_eq!(moved, quarter != *last_quarter, "step {step}");
        }
        last = Some((quarter, pixels));

        // And each shadow is placed at the pen position its letter drew at.
        let drawn_x = |letter: &PhysicalGlyph| letter.x as f32 + letter.cache_key.x_bin.as_float();
        let drawn = rig.text().drawn_letters_for_test();
        let drawn: Vec<f32> = drawn.iter().map(drawn_x).collect();
        let pens = rig.text().shadows_for_test().take_placed_pens_for_test();
        assert!(!pens.is_empty(), "step {step} places shadows");
        for [pen, _] in pens {
            assert!(drawn.contains(&pen), "step {step}: a shadow at {pen}");
        }
    }
    let letters: HashSet<_> = over_the_drift.iter().map(|key| key.glyph_id).collect();
    assert_eq!(over_the_drift.len(), 4 * letters.len());
}
