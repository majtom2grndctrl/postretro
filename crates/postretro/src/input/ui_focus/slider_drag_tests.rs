// Slider drags in the focus engine: where one starts, what it sets, what ends
// it, and how focus behaves under it.
// See: context/lib/ui.md §4

use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::tree::{FocusRect, FocusRectList, FocusRectOwner, NodeInteraction};

use super::{InputMode, SliderSet, UiFocusEngine};
use crate::input::ui_dispatch::{PointerPos, UiIntent, UiIntentPayload};
use crate::input::ui_nav::NavIntent;
use crate::input::ui_pointer::PointerIntent;

const TREE: &str = "menu#1";

fn at(x: f64) -> PointerPos {
    PointerPos { x, y: 10.0 }
}

fn stop(id: &str, rect: [f32; 4], interaction: NodeInteraction) -> FocusRect {
    FocusRect {
        id: id.to_string(),
        rect,
        z: 0,
        group: None,
        neighbors: Default::default(),
        interaction: Some(interaction),
        selected: None,
        checked: None,
        disabled: false,
        tablist: None,
        clip: None,
    }
}

/// `volume`: a 300 px wide slider whose track is its first 101 px, so pixel `n`
/// is `n / 100`. `back`: a button under it.
fn menu() -> FocusRectList {
    let volume = NodeInteraction::Slider {
        slot: "audio.master".to_string(),
        min: 0.0,
        max: 1.0,
        step: 0.1,
        captures_nav: vec!["nav.left".into(), "nav.right".into()],
        track: [0.0, 6.0, 101.0, 8.0],
    };
    let back = NodeInteraction::Button {
        on_press: "back".to_string(),
        repeat_on_hold: None,
    };
    FocusRectList {
        rects: vec![
            stop("volume", [0.0, 0.0, 300.0, 20.0], volume),
            stop("back", [0.0, 40.0, 300.0, 20.0], back),
        ],
        owner: Some(FocusRectOwner {
            name: "menu".to_string(),
            tier: ScopeTier::Mod,
        }),
        ..Default::default()
    }
}

fn press(x: f64) -> UiIntentPayload {
    press_at(at(x))
}

fn press_at(pos: PointerPos) -> UiIntentPayload {
    UiIntentPayload::Pointer(PointerIntent::Press { pos, primary: true })
}

fn drag(x: f64) -> UiIntentPayload {
    UiIntentPayload::Pointer(PointerIntent::Drag { pos: at(x) })
}

fn release(pos: Option<PointerPos>) -> UiIntentPayload {
    UiIntentPayload::Pointer(PointerIntent::Release { pos })
}

const CANCEL: UiIntentPayload = UiIntentPayload::Pointer(PointerIntent::Cancel);

fn drive_in(
    engine: &mut UiFocusEngine,
    tree: &str,
    rects: Option<&FocusRectList>,
    events: &[UiIntentPayload],
) -> Vec<SliderSet> {
    let intents: Vec<UiIntent> = events
        .iter()
        .map(|payload| UiIntent {
            seq: 0,
            payload: payload.clone(),
        })
        .collect();
    engine.drive_slider_drag(tree, rects, &intents)
}

fn drive(engine: &mut UiFocusEngine, events: &[UiIntentPayload]) -> Vec<f32> {
    let sets = drive_in(engine, TREE, Some(&menu()), events);
    sets.into_iter().map(|set| set.value).collect()
}

fn focus_after(engine: &mut UiFocusEngine, navs: &[NavIntent], cursor: PointerPos) -> String {
    let list = menu();
    let result = engine.tick(
        Some(TREE),
        Some(&list),
        navs,
        Some(cursor),
        &[],
        InputMode::Pointer,
        0.016,
    );
    result.focused.expect("something is focused")
}

#[test]
fn a_press_sets_the_value_and_a_held_drag_follows_until_release() {
    let mut engine = UiFocusEngine::new();
    assert_eq!(drive(&mut engine, &[press(50.0)]), [0.5]);
    assert_eq!(drive(&mut engine, &[drag(81.0)]), [0.8]);
    assert!(
        drive(&mut engine, &[]).is_empty(),
        "a still pointer sets nothing"
    );
    assert_eq!(
        drive(&mut engine, &[drag(60.0), release(Some(at(19.0)))]),
        [0.2]
    );
    assert!(drive(&mut engine, &[drag(90.0)]).is_empty(), "released");
}

#[test]
fn the_whole_height_of_the_slider_is_pressable() {
    for y in [0.0, 19.0] {
        let mut engine = UiFocusEngine::new();
        assert_eq!(
            drive(&mut engine, &[press_at(PointerPos { x: 30.0, y })]),
            [0.3]
        );
    }
}

#[test]
fn a_press_that_is_not_on_an_offered_track_drags_nothing() {
    let mut disabled = menu();
    disabled.rects[0].disabled = true;
    let mut clipped = menu();
    clipped.rects[0].clip = Some([60.0, 0.0, 240.0, 20.0]);
    let mut covered = menu();
    covered.rects[1].rect = [40.0, 0.0, 40.0, 20.0];
    covered.rects[1].z = 1;
    let secondary = UiIntentPayload::Pointer(PointerIntent::Press {
        pos: at(50.0),
        primary: false,
    });
    let cases = [
        ("the readout", menu(), press(101.0)),
        ("a disabled slider", disabled, press(50.0)),
        ("the scrolled-out part", clipped, press(50.0)),
        ("a stop drawn over it", covered, press(50.0)),
        ("another button", menu(), secondary),
    ];
    for (what, list, event) in cases {
        let mut engine = UiFocusEngine::new();
        let sets = drive_in(&mut engine, TREE, Some(&list), &[event, drag(70.0)]);
        assert!(sets.is_empty(), "{what}: {sets:?}");
        assert!(!engine.slider_drag_held(), "{what}");
    }
}

#[test]
fn leaving_the_slider_or_the_window_keeps_the_drag() {
    let mut engine = UiFocusEngine::new();
    drive(&mut engine, &[press(50.0)]);
    let far = |x, y| {
        UiIntentPayload::Pointer(PointerIntent::Drag {
            pos: PointerPos { x, y },
        })
    };
    assert_eq!(
        drive(&mut engine, &[far(30.0, 900.0)]),
        [0.3],
        "off the slider"
    );
    assert_eq!(
        drive(&mut engine, &[far(-4000.0, 10.0)]),
        [0.0],
        "past the window"
    );
    assert!(
        drive(&mut engine, &[]).is_empty(),
        "outside, nothing reported"
    );
    assert_eq!(drive(&mut engine, &[drag(70.0)]), [0.7], "back again");
}

#[test]
fn everything_that_takes_the_slider_away_ends_the_drag() {
    let mut hidden = menu();
    hidden.rects.remove(0);
    let mut disabled = menu();
    disabled.rects[0].disabled = true;
    let mut replaced = menu();
    replaced.owner.as_mut().unwrap().tier = ScopeTier::Level;
    let cases = [
        (
            "release with no position",
            TREE,
            Some(menu()),
            Some(release(None)),
        ),
        ("cancel", TREE, Some(menu()), Some(CANCEL)),
        ("another tree", "dialog#2", Some(menu()), None),
        ("no export", TREE, None, None),
        ("a hidden slider", TREE, Some(hidden), None),
        ("a disabled slider", TREE, Some(disabled), None),
        ("a replaced tree", TREE, Some(replaced), None),
    ];
    for (what, tree, list, event) in cases {
        let mut engine = UiFocusEngine::new();
        drive(&mut engine, &[press(50.0)]);
        let events: Vec<_> = event.into_iter().chain([drag(90.0)]).collect();
        let sets = drive_in(&mut engine, tree, list.as_ref(), &events);
        assert!(sets.is_empty(), "{what}: {sets:?}");
        assert!(engine.slider_drag_held(), "{what}: held up to this frame");
        assert!(drive(&mut engine, &[drag(90.0)]).is_empty(), "{what}");
        assert!(!engine.slider_drag_held(), "{what}");
    }
}

#[test]
fn a_nav_press_ends_the_drag_after_the_moves_before_it() {
    let nav = UiIntentPayload::Nav(NavIntent::Down);
    let mut engine = UiFocusEngine::new();
    drive(&mut engine, &[press(50.0)]);
    assert_eq!(
        drive(&mut engine, &[drag(60.0), nav.clone(), drag(90.0)]),
        [0.6]
    );
    assert!(drive(&mut engine, &[drag(90.0)]).is_empty());

    // A press after the nav is a new drag, marked to land after its step.
    let sets = drive_in(
        &mut engine,
        TREE,
        Some(&menu()),
        &[press(20.0), nav, press(80.0)],
    );
    let landed: Vec<_> = sets.iter().map(|s| (s.value, s.after_nav)).collect();
    assert_eq!(landed, [(0.2, false), (0.8, true)]);
}

#[test]
fn hover_moves_focus_only_when_no_drag_is_down() {
    let over_back = PointerPos { x: 50.0, y: 50.0 };
    let mut engine = UiFocusEngine::new();
    assert_eq!(focus_after(&mut engine, &[], at(50.0)), "volume");
    drive(&mut engine, &[press(50.0)]);
    assert_eq!(focus_after(&mut engine, &[], over_back), "volume");
    drive(&mut engine, &[release(Some(over_back))]);
    assert_eq!(focus_after(&mut engine, &[], over_back), "back");
}

#[test]
fn a_drag_stops_a_held_arrow_from_repeating() {
    let list = menu();
    let mut engine = UiFocusEngine::new();
    let tick = |engine: &mut UiFocusEngine, dt| {
        engine
            .tick(
                Some(TREE),
                Some(&list),
                &[],
                None,
                &[],
                InputMode::Focus,
                dt,
            )
            .slider_steps
    };
    tick(&mut engine, 0.0);
    let hold = |engine: &mut UiFocusEngine| engine.arm_slider_repeat(&list, NavIntent::Right);

    hold(&mut engine);
    tick(&mut engine, 0.0);
    assert_eq!(tick(&mut engine, 0.45), 1, "the held arrow repeats");
    drive(&mut engine, &[press(50.0)]);
    assert_eq!(tick(&mut engine, 0.45), 0, "pressed over a held arrow");

    // An arrow captured on the drag's own frame, ahead of the press.
    drive(
        &mut engine,
        &[UiIntentPayload::Nav(NavIntent::Right), press(50.0)],
    );
    hold(&mut engine);
    tick(&mut engine, 0.0);
    assert_eq!(tick(&mut engine, 0.45), 0);
}
