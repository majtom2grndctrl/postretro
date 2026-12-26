// Layout and drawing share one cache of shaped words. What proves a word came
// from it is a planted run: the test swaps a cached run's glyphs for another
// word's, and the text then draws that other word. Self-skips when no GPU
// adapter is present.
//
// See: context/lib/ui.md §5

use glyphon::cosmic_text::{AttrsOwned, ShapeGlyph, ShapeRunKey};
use postretro_entities::PresentationFact;
use postretro_scripting_core::data_descriptors::{
    PresentationTemplate, PresentationTemplateFade, PresentationTemplateMotion,
    PresentationTemplateSpawnScatter,
};
use postretro_ui::descriptor::{
    BindSource, FontStyle, FontWeight, TextBind, TextShadowValue, TextWidget, Widget,
};
use postretro_ui::text::{
    FaceRequest, FontSystem, UI_FONT_FAMILY, UI_MONO_FONT_FAMILY, build_embedded_font_system,
    measure_run,
};
use postretro_ui::theme::{ThemeDescriptor, UiTheme};

use super::layout::Anchor;
use super::text_test_fixtures::{
    Item, Rig, SIZE, differing_pixels, hud_entry, layer, register_titles, text, text_widget,
};
use super::tree::{ImageSizes, TweenClock, UiDrawData};
use super::{TextPrepareStats, UiText};
use crate::render::PresentationDrawInput;
use crate::render::gpu_test_harness::{Readback, gpu_or_skip};

/// A rig with the engine's fonts alone, so no host font supplies a character.
fn rig(test: &str) -> Option<Rig> {
    let mut rig = Rig::new(gpu_or_skip(test)?);
    rig.font_system = build_embedded_font_system();
    Some(rig)
}

/// The key `word` is cached under when it is a whole text in the engine's face.
fn run_key(fonts: &mut FontSystem, word: &str) -> ShapeRunKey {
    let attrs = fonts.attrs(FaceRequest::regular(UI_FONT_FAMILY), word);
    ShapeRunKey {
        text: word.to_owned(),
        default_attrs: AttrsOwned::new(&attrs),
        attrs_spans: Vec::new(),
    }
}

/// Looking a run up counts as a use, which keeps it past the next clean-up.
fn cached_run(fonts: &mut FontSystem, word: &str) -> Option<Vec<ShapeGlyph>> {
    let key = run_key(fonts, word);
    fonts.cosmic_mut().shape_run_cache.get(&key).cloned()
}

/// Make the cached run of `word` draw `other`, which is as long.
fn plant(fonts: &mut FontSystem, word: &str, other: &str) {
    let mut planted = cached_run(fonts, word).expect("the word is cached");
    measure_run(
        fonts,
        other,
        SIZE,
        FaceRequest::regular(UI_FONT_FAMILY),
        1.0,
    );
    let other = cached_run(fonts, other).expect("measuring caches the other word");
    assert_eq!(planted.len(), other.len());
    for (glyph, other) in planted.iter_mut().zip(other) {
        glyph.glyph_id = other.glyph_id;
        glyph.x_advance = other.x_advance;
    }
    let key = run_key(fonts, word);
    fonts.cosmic_mut().shape_run_cache.insert(key, planted);
}

#[test]
fn drawing_reuses_the_run_layout_shaped_at_another_size() {
    let Some(mut rig) = rig("drawing_reuses_the_run_layout_shaped_at_another_size") else {
        return;
    };
    let root = Widget::Text(text_widget("CORE", 96.0));
    let entry = hud_entry(Anchor::TopLeft, [40.0, 40.0], root);
    let laid_out = rig.lay_out(&entry, &UiTheme::engine_default(), 0);
    // Layout measures at the size it lays out for, so another one is drawn.
    let core = UiText {
        font_size: 1.5 * laid_out.texts[0].font_size,
        ..laid_out.texts[0].clone()
    };
    // Second in its span: where a text sits must not keep it from the cache.
    let after_another = |t: UiText| {
        let first = text("HP", [8.0, 8.0], SIZE);
        [layer(vec![Item::Text(first), Item::Text(t)])]
    };

    // Nothing has drawn yet, so layout alone left the run.
    plant(&mut rig.font_system, "CORE", "WAVE");
    let drawn = rig.frame(&after_another(core.clone()));

    let as_wave = UiText {
        content: "WAVE".into(),
        ..core
    };
    assert_eq!(
        differing_pixels(&drawn.pixels, &rig.reference(&after_another(as_wave))),
        0,
        "the first frame draws the run layout left"
    );
}

/// Two layers of texts that repeat words across sizes, faces, weights, slants,
/// spans and both layers, with panels between.
fn mixed_screen(shift: f32, alpha: u8) -> [UiDrawData; 2] {
    let line = |content: &str, x: f32, y: f32, size: f32, family: &str, weight, style| {
        let face = FaceRequest {
            family,
            weight,
            style,
        };
        let position = [x + shift, y + shift];
        Item::Text(UiText::new(
            content,
            position,
            size,
            [255, 255, 255, alpha],
            face,
        ))
    };
    let (regular, strong) = (FontWeight::REGULAR, FontWeight::STRONG);
    let (upright, slanted) = (FontStyle::Normal, FontStyle::Italic);
    let (inter, mono) = (UI_FONT_FAMILY, UI_MONO_FONT_FAMILY);
    [
        layer(vec![
            line("CORE 12", 4.0, 2.0, 24.0, inter, regular, upright),
            line("CORE 12", 130.0, 2.0, 18.0, "Titles", regular, upright),
            Item::Panel([0.0, 30.0, 120.0, 40.0], [0.1, 0.1, 0.6, 1.0]),
            line("CORE 12", 4.0, 34.0, 24.0, inter, strong, upright),
            line("CORE >> 12", 130.0, 34.0, 18.0, inter, regular, slanted),
            Item::Panel([100.0, 20.0, 60.0, 80.0], [0.6, 0.1, 0.1, 0.5]),
            // Its `>>` runs right to left, and none of these fonts has its
            // letters: they draw as boxes.
            line("אב >> גד", 4.0, 66.0, 20.0, inter, regular, slanted),
            line("CORE 12", 130.0, 66.0, 20.0, "Titles", strong, slanted),
        ]),
        layer(vec![
            line("CORE 12", 4.0, 98.0, 16.0, mono, regular, upright),
            line("12 CORE", 130.0, 98.0, 30.0, inter, regular, upright),
            Item::Panel([60.0, 110.0, 120.0, 40.0], [0.1, 0.5, 0.1, 1.0]),
            line("CORE >> 12", 4.0, 130.0, 22.0, "Titles", regular, slanted),
            line("CORE 12", 150.0, 130.0, 22.0, mono, strong, upright),
        ]),
    ]
}

#[test]
fn text_that_shares_words_draws_the_pixels_of_text_shaped_alone() {
    let test = "text_that_shares_words_draws_the_pixels_of_text_shaped_alone";
    let (Some(mut sharing), Some(mut alone)) = (rig(test), rig(test)) else {
        return;
    };
    for rig in [&mut sharing, &mut alone] {
        register_titles(&mut rig.font_system, "ChakraPetch-Regular.ttf");
    }
    alone.text().shape_texts_alone_for_test();
    // Every text is measured first, at another size.
    for t in mixed_screen(0.0, 255).iter().flat_map(|draw| &draw.texts) {
        let size = t.font_size / 1.5;
        measure_run(&mut sharing.font_system, &t.content, size, t.face(), 1.0);
    }

    let mut last = None;
    for (what, shift, alpha) in [("first", 0.0, 255), ("moved", 3.4, 255), ("faded", 3.4, 90)] {
        let layers = mixed_screen(shift, alpha);
        let drawn = sharing.frame(&layers).pixels;
        let expected = alone.frame(&layers).pixels;
        assert_eq!(differing_pixels(&drawn, &expected), 0, "{what} frame");
        if let Some(last) = last.replace(drawn) {
            let changed = differing_pixels(&last, &expected);
            assert!(changed > 0, "the {what} frame shows no change");
        }
    }
}

#[test]
fn texts_that_move_scroll_or_fade_reuse_their_runs_beside_a_word_never_seen() {
    let test = "texts_that_move_scroll_or_fade_reuse_their_runs_beside_a_word_never_seen";
    let Some(mut rig) = rig(test) else {
        return;
    };
    let build = |[moves, scrolls, fades, changes]: [&str; 4], later: bool| {
        let shift = if later { 5.0 } else { 0.0 };
        let mut draw = UiDrawData::default();
        draw.push_text(text(moves, [8.0 + shift, 8.0], SIZE));
        draw.set_clip(Some([0.0, 50.0, 200.0, 20.0 + shift]));
        draw.push_text(text(scrolls, [8.0, 50.0 - shift], SIZE));
        draw.set_clip(None);
        let mut faded = text(fades, [8.0, 90.0], SIZE);
        faded.color[3] = if later { 120 } else { 255 };
        draw.push_text(faded);
        draw.push_text(text(changes, [8.0, 130.0], SIZE));
        [draw]
    };
    rig.frame(&build(["MOVE", "ROLL", "FADE", "BEFORE"], false));
    for (word, other) in [("MOVE", "DOOR"), ("ROLL", "LAMP"), ("FADE", "WIRE")] {
        plant(&mut rig.font_system, word, other);
    }
    let after = rig.frame(&build(["MOVE", "ROLL", "FADE", "UNSEEN"], true));
    let expected = rig.reference(&build(["DOOR", "LAMP", "WIRE", "UNSEEN"], true));
    assert_eq!(differing_pixels(&after.pixels, &expected), 0);
}

/// Where the title's left edge lands, and the frame that shows it.
fn show_title(rig: &mut Rig, theme_generation: u64) -> (f32, Readback) {
    let theme = UiTheme::engine_default().with_override(&ThemeDescriptor {
        fonts: [("title".to_string(), "Titles".to_string())].into(),
        ..Default::default()
    });
    // Anchored by its right edge, so its left one follows its measured width.
    let title = Widget::Text(TextWidget {
        font: Some("title".into()),
        text_shadow: Some(TextShadowValue::Off),
        ..text_widget("REACTOR", 96.0)
    });
    let entry = hud_entry(Anchor::TopRight, [-40.0, 40.0], title);
    let draw = rig.lay_out(&entry, &theme, theme_generation);
    (draw.texts[0].position[0], rig.frame(&[draw]).pixels)
}

#[test]
fn registering_or_replacing_a_family_remeasures_and_redraws_its_text_on_the_next_frame() {
    let test =
        "registering_or_replacing_a_family_remeasures_and_redraws_its_text_on_the_next_frame";
    let Some(mut rig) = rig(test) else {
        return;
    };
    // The theme names the family before any file supplies it.
    let mut before = show_title(&mut rig, 0);
    for (theme_generation, file) in [(1, "ChakraPetch-Regular.ttf"), (2, "ChakraPetch-Bold.ttf")] {
        register_titles(&mut rig.font_system, file);
        let after = show_title(&mut rig, theme_generation);

        let mut fresh = self::rig(test).expect("the adapter opened above");
        register_titles(&mut fresh.font_system, file);
        let expected = show_title(&mut fresh, 0);
        assert!((after.0 - expected.0).abs() < 0.01, "{file} width");
        assert!((after.0 - before.0).abs() > 0.5, "{file} changes the width");
        assert_eq!(differing_pixels(&after.1, &expected.1), 0, "{file} letters");
        before = after;
    }
}

#[test]
fn a_character_lent_by_a_family_the_text_does_not_name_changes_as_that_family_does() {
    let test = "a_character_lent_by_a_family_the_text_does_not_name_changes_as_that_family_does";
    let Some(mut rig) = rig(test) else {
        return;
    };
    // Inter has no Thai; Chakra Petch does.
    let layers = [layer(vec![Item::Text(text("HPกHP", [8.0, 8.0], 48.0))])];
    let mut before = rig.frame(&layers).pixels;
    for file in ["ChakraPetch-Regular.ttf", "ChakraPetch-Bold.ttf"] {
        register_titles(&mut rig.font_system, file);
        let after = rig.frame(&layers).pixels;

        let mut fresh = self::rig(test).expect("the adapter opened above");
        register_titles(&mut fresh.font_system, file);
        let expected = fresh.frame(&layers).pixels;
        assert_eq!(differing_pixels(&after, &expected), 0, "{file}");
        let changed = differing_pixels(&after, &before);
        assert!(changed > 0, "{file} changes the character");
        before = after;
    }
}

/// UI frames between clean-ups. Written out here, not read from the UI crate, so
/// these tests notice a change to it.
const CLEANUP_CADENCE: u32 = 120;
/// More than two clean-ups, the last on the last frame.
const FRAMES: u32 = 3 * CLEANUP_CADENCE;

/// A number no other frame shows.
fn number(frame: u32) -> String {
    (1000 + frame).to_string()
}

/// After `FRAMES` frames, each showing its own number.
fn assert_only_numbers_since_the_previous_clean_up_are_cached(fonts: &mut FontSystem) {
    for frame in 0..FRAMES {
        let recent = frame >= FRAMES - CLEANUP_CADENCE;
        let cached = cached_run(fonts, &number(frame)).is_some();
        assert_eq!(cached, recent, "the number of frame {frame} is cached");
    }
}

#[test]
fn numbers_drawn_once_leave_the_cache_while_a_moving_text_keeps_its_run() {
    let test = "numbers_drawn_once_leave_the_cache_while_a_moving_text_keeps_its_run";
    let Some(mut rig) = rig(test) else {
        return;
    };
    let build = |moving: &str, frame: u32| {
        let x = 8.0 + (frame % 40) as f32;
        [layer(vec![
            Item::Text(text(moving, [x, 8.0], SIZE)),
            Item::Text(text(&number(frame), [8.0, 60.0], SIZE)),
        ])]
    };
    rig.frame(&build("MOVE", 0));
    plant(&mut rig.font_system, "MOVE", "DOOR");
    for frame in 1..FRAMES {
        rig.frame(&build("MOVE", frame));
    }
    assert_only_numbers_since_the_previous_clean_up_are_cached(&mut rig.font_system);

    let last = rig.frame(&build("MOVE", FRAMES));
    let expected = rig.reference(&build("DOOR", FRAMES));
    assert_eq!(
        differing_pixels(&last.pixels, &expected),
        0,
        "the moving text still draws the run its first frame shaped"
    );
}

#[test]
fn numbers_laid_out_off_screen_leave_the_cache_while_nothing_drawn_changes() {
    let test = "numbers_laid_out_off_screen_leave_the_cache_while_nothing_drawn_changes";
    let hud = layer(vec![Item::Text(text("HP 100", [8.0, 8.0], SIZE))]);
    for (what, drawn) in [("a still HUD", hud), ("nothing", UiDrawData::default())] {
        let Some(mut rig) = rig(test) else {
            return;
        };
        rig.pass
            .replace_presentation_templates(vec![damage_number()]);
        for frame in 0..FRAMES {
            let off_screen = lay_out_damage_number_off_screen(&mut rig, frame);
            assert!(off_screen.texts.is_empty(), "the number is off screen");
            let stats = rig.frame(&[off_screen, drawn.clone()]).stats;
            assert!(
                frame == 0 || stats == TextPrepareStats::default(),
                "drawing {what}, frame {frame} changed the drawn text"
            );
        }
        assert_only_numbers_since_the_previous_clean_up_are_cached(&mut rig.font_system);
    }
}

fn damage_number() -> PresentationTemplate {
    PresentationTemplate {
        id: "damage".into(),
        root: Widget::Text(TextWidget {
            bind: Some(TextBind {
                source: BindSource::Fact {
                    fact: "amount".into(),
                },
                format: None,
                decimal_places: Some(0),
                tween: None,
            }),
            ..text_widget("0", 96.0)
        }),
        lifetime_ms: 1,
        motion: PresentationTemplateMotion {
            rise: 0.0,
            easing: Default::default(),
        },
        fade: PresentationTemplateFade { start_ms: 1 },
        spawn_scatter: PresentationTemplateSpawnScatter { radius: 0.0 },
        world_anchor: None,
    }
}

fn lay_out_damage_number_off_screen(rig: &mut Rig, frame: u32) -> UiDrawData {
    let amount = number(frame).parse().expect("a number");
    let input = PresentationDrawInput {
        instance_id: 1,
        template: "damage".into(),
        facts: [("amount".to_string(), PresentationFact::Number(amount))].into(),
        anchor: [0.0, 0.0],
        opacity: 1.0,
        visible: false,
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
