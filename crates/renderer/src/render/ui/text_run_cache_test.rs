// Layout and drawing share one cache of shaped words. What proves a word came
// from it is a planted run: the test swaps a cached run's glyphs for another
// word's, and the text then draws that other word. Self-skips when no GPU
// adapter is present.
//
// See: context/lib/ui.md §5

use glyphon::cosmic_text::{AttrsOwned, ShapeGlyph, ShapeRunKey};
use postretro_ui::descriptor::{AnchoredTree, CaptureMode, ColorValue, TextWidget, Widget};
use postretro_ui::text::{FaceRequest, FontSystem, UI_FONT_FAMILY};

use super::UiText;
use super::text_test_fixtures::{Item, Rig, SIZE, differing_pixels, layer, text};
use super::tree::UiDrawData;
use crate::render::gpu_test_harness::try_init_gpu;

macro_rules! rig_or_skip {
    () => {
        match try_init_gpu() {
            Some(ctx) => Rig::new(ctx),
            None => {
                eprintln!("[text_run_cache_test] skipping: no GPU adapter available");
                return;
            }
        }
    };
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

fn cached_run(fonts: &mut FontSystem, word: &str) -> Option<Vec<ShapeGlyph>> {
    let key = run_key(fonts, word);
    fonts.cosmic_mut().shape_run_cache.get(&key).cloned()
}

/// Make the cached run of `word` draw `other`. Both must be cached, and as long
/// as each other.
fn plant(fonts: &mut FontSystem, word: &str, other: &str) {
    let mut planted = cached_run(fonts, word).expect("the word is cached");
    let other = cached_run(fonts, other).expect("the other word is cached");
    assert_eq!(planted.len(), other.len());
    for (glyph, other) in planted.iter_mut().zip(other) {
        glyph.glyph_id = other.glyph_id;
        glyph.x_advance = other.x_advance;
    }
    let key = run_key(fonts, word);
    fonts.cosmic_mut().shape_run_cache.insert(key, planted);
}

const LOGICAL_SIZE: f32 = 96.0;

/// Lay `content` out through the retained tree of the bottom modal layer.
fn lay_out(rig: &mut Rig, content: &str) -> UiDrawData {
    let tree = AnchoredTree {
        anchor: super::layout::Anchor::TopLeft,
        offset: [40.0, 40.0],
        root: Widget::Text(TextWidget {
            content: content.into(),
            font_size: LOGICAL_SIZE,
            color: ColorValue::Literal([1.0; 4]),
            font: None,
            font_weight: None,
            font_style: None,
            bind: None,
            style_ranges: None,
            id: None,
            focus_neighbors: Default::default(),
            visible_when: None,
            role: None,
            mask: false,
            text_shadow: None,
        }),
        capture_mode: CaptureMode::Passthrough,
        initial_focus: None,
        text_entry_target: None,
        accessible_name: None,
        role: None,
        restore_on_return: None,
        background: None,
    };
    let entry = postretro_ui::UiTreeEntry {
        name: "hud".into(),
        tier: postretro_ui::modal_stack::ScopeTier::Engine,
        capture_mode: tree.capture_mode,
        descriptor: tree,
        on_commit: None,
    };
    rig.pass.layout_gameplay_tree(
        &mut rig.font_system,
        0,
        &entry,
        rig.size,
        &super::tree::ImageSizes::new(),
        0,
        &Default::default(),
        &super::tree::CellValues::new(),
        &super::theme::UiTheme::engine_default(),
        0,
        postretro_ui::tree::TweenClock::easing(0.0),
        postretro_ui::tree::ScrollInput::default(),
    )
}

#[test]
fn drawing_reuses_the_run_layout_shaped_at_another_size() {
    let mut rig = rig_or_skip!();
    let wave = lay_out(&mut rig, "WAVE").texts.remove(0);
    let core = lay_out(&mut rig, "CORE").texts.remove(0);
    assert_ne!(
        core.font_size, LOGICAL_SIZE,
        "layout and drawing shape at different sizes here"
    );
    // Second in its span: where a text sits must not keep it from the cache.
    let after_another = |t: UiText| {
        let first = text("HP", [8.0, 8.0], SIZE);
        [layer(vec![Item::Text(first), Item::Text(t)])]
    };

    // Nothing has drawn yet, so layout alone left both runs.
    plant(&mut rig.font_system, "CORE", "WAVE");
    let drawn = rig.frame(&after_another(core.clone()));

    let as_wave = UiText {
        content: wave.content,
        ..core
    };
    assert_eq!(
        differing_pixels(&drawn.pixels, &rig.reference(&after_another(as_wave))),
        0,
        "the first frame draws the run layout left"
    );
}
