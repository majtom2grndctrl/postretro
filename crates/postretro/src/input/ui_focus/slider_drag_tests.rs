// Slider drags in the focus engine: where one starts, what it sets, what ends
// it, and how focus behaves under it.
// See: context/lib/ui.md §4

use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::tree::{
    FocusGroup, FocusKind, FocusRect, FocusRectList, FocusRectOwner, NodeInteraction, RepeatPolicy,
};

use super::{FocusEvent, FocusTickResult, InputMode, SliderSet, SliderWrite, UiFocusEngine};
use crate::input::ui_dispatch::PointerPos;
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
        on_press: "back".into(),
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

fn press(x: f64) -> FocusEvent {
    press_at(at(x))
}

fn press_at(pos: PointerPos) -> FocusEvent {
    FocusEvent::Pointer(PointerIntent::Press { pos, primary: true })
}

fn drag(x: f64) -> FocusEvent {
    FocusEvent::Pointer(PointerIntent::Drag { pos: at(x) })
}

fn release(pos: Option<PointerPos>) -> FocusEvent {
    FocusEvent::Pointer(PointerIntent::Release { pos })
}

const CANCEL: FocusEvent = FocusEvent::Pointer(PointerIntent::Cancel);

fn advance(
    engine: &mut UiFocusEngine,
    list: &FocusRectList,
    events: &[FocusEvent],
    dt: f32,
) -> FocusTickResult {
    engine.advance(Some(TREE), Some(list), events, None, InputMode::Focus, dt)
}

fn drive_in(
    engine: &mut UiFocusEngine,
    tree: &str,
    rects: Option<&FocusRectList>,
    events: &[FocusEvent],
) -> Vec<SliderSet> {
    let result = engine.advance(Some(tree), rects, events, None, InputMode::Focus, 0.0);
    let set = |write| match write {
        SliderWrite::Set(set) => Some(set),
        SliderWrite::Step(_) => None,
    };
    result.slider_writes.into_iter().filter_map(set).collect()
}

fn drive(engine: &mut UiFocusEngine, events: &[FocusEvent]) -> Vec<f32> {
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
    let secondary = FocusEvent::Pointer(PointerIntent::Press {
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
        FocusEvent::Pointer(PointerIntent::Drag {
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
    let nav = FocusEvent::Nav(NavIntent::Down);
    let mut engine = UiFocusEngine::new();
    drive(&mut engine, &[press(50.0)]);
    assert_eq!(drive(&mut engine, &[drag(60.0), nav, drag(90.0)]), [0.6]);
    assert!(drive(&mut engine, &[drag(90.0)]).is_empty());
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

/// `writes` as `(slot, signed steps)` or `(slot, value)`, in order.
fn landed(result: &FocusTickResult) -> Vec<(&str, f32)> {
    let writes = result.slider_writes.iter();
    writes
        .map(|write| match write {
            SliderWrite::Step(step) => (step.slot.as_str(), step.steps as f32),
            SliderWrite::Set(set) => (set.slot.as_str(), set.value),
        })
        .collect()
}

#[test]
fn a_drag_stops_a_held_arrow_from_repeating() {
    let list = menu();
    let mut engine = UiFocusEngine::new();
    let right = FocusEvent::Nav(NavIntent::Right);
    advance(&mut engine, &list, &[right], 0.0);
    let repeated = advance(&mut engine, &list, &[], 0.45);
    assert_eq!(landed(&repeated), [("audio.master", 1.0)], "held");
    advance(&mut engine, &list, &[press(50.0)], 0.0);
    let after = advance(&mut engine, &list, &[], 0.45);
    assert!(landed(&after).is_empty(), "pressed over a held arrow");

    // An arrow with a whole click after it on the same frame.
    let events = [right, press(50.0), release(Some(at(50.0)))];
    let clicked = advance(&mut engine, &list, &events, 0.0);
    assert_eq!(
        landed(&clicked),
        [("audio.master", 1.0), ("audio.master", 0.5)]
    );
    let after = advance(&mut engine, &list, &[], 0.45);
    assert!(landed(&after).is_empty(), "the button is already up");
}

// --- Nav and pointer events that share a frame ---

/// Slider `a`, slider `b` and button `c`, 40 px apart in one column, with `a`
/// focused first.
fn column() -> FocusRectList {
    let mut list = menu();
    let mut b = list.rects[0].clone();
    b.id = "b".to_string();
    b.rect[1] = 40.0;
    let Some(NodeInteraction::Slider { slot, .. }) = &mut b.interaction else {
        panic!("volume is a slider");
    };
    *slot = "audio.sfx".to_string();
    list.rects[0].id = "a".to_string();
    list.rects[1].id = "c".to_string();
    list.rects[1].rect[1] = 80.0;
    list.rects.insert(1, b);
    for rect in &mut list.rects {
        rect.group = Some(0);
    }
    list.groups = vec![FocusGroup {
        kind: FocusKind::Linear,
        wrap: false,
        repeat: None,
        members: vec![0, 1, 2],
        parent: None,
        bounds: [0.0, 0.0, 300.0, 100.0],
        axis: None,
    }];
    list
}

const PRESS_B: FocusEvent = FocusEvent::Pointer(PointerIntent::Press {
    pos: PointerPos { x: 50.0, y: 50.0 },
    primary: true,
});

#[test]
fn each_event_acts_on_the_focus_the_one_before_it_left() {
    let nav = FocusEvent::Nav;
    struct Case {
        events: Vec<FocusEvent>,
        focused: &'static str,
        activated: Vec<&'static str>,
        writes: Vec<(&'static str, f32)>,
    }
    let cases = [
        // An arrow after a press steps the pressed slider, not the old one.
        Case {
            events: vec![PRESS_B, nav(NavIntent::Right)],
            focused: "b",
            activated: vec!["b"],
            writes: vec![("audio.sfx", 0.5), ("audio.sfx", 1.0)],
        },
        // An arrow before it steps the slider focused then.
        Case {
            events: vec![nav(NavIntent::Right), PRESS_B],
            focused: "b",
            activated: vec!["b"],
            writes: vec![("audio.master", 1.0), ("audio.sfx", 0.5)],
        },
        // A move after a press never activates where it lands.
        Case {
            events: vec![PRESS_B, nav(NavIntent::Down)],
            focused: "c",
            activated: vec!["b"],
            writes: vec![("audio.sfx", 0.5)],
        },
        Case {
            events: vec![nav(NavIntent::Down), PRESS_B],
            focused: "b",
            activated: vec!["b"],
            writes: vec![("audio.sfx", 0.5)],
        },
        Case {
            events: vec![nav(NavIntent::Confirm), nav(NavIntent::Down)],
            focused: "b",
            activated: vec!["a"],
            writes: vec![],
        },
        Case {
            events: vec![nav(NavIntent::Confirm), PRESS_B],
            focused: "b",
            activated: vec!["a", "b"],
            writes: vec![("audio.sfx", 0.5)],
        },
    ];
    let list = column();
    for case in cases {
        let mut engine = UiFocusEngine::new();
        advance(&mut engine, &list, &[], 0.0);
        let result = advance(&mut engine, &list, &case.events, 0.0);
        let events = &case.events;
        assert_eq!(result.focused.as_deref(), Some(case.focused), "{events:?}");
        assert_eq!(result.activations, case.activated, "{events:?}");
        assert_eq!(landed(&result), case.writes, "{events:?}");
    }
}

#[test]
fn a_held_confirm_repeats_only_the_button_it_was_pressed_on() {
    let mut list = column();
    for rect in &mut list.rects {
        rect.interaction = Some(NodeInteraction::Button {
            on_press: rect.id.clone().into(),
            repeat_on_hold: Some(RepeatPolicy {
                initial_delay_ms: 300.0,
                interval_ms: 100.0,
            }),
        });
    }
    let confirm = FocusEvent::Nav(NavIntent::Confirm);
    let mut engine = UiFocusEngine::new();
    advance(&mut engine, &list, &[confirm], 0.0);
    assert_eq!(advance(&mut engine, &list, &[], 0.35).activations, ["a"]);

    let down = FocusEvent::Nav(NavIntent::Down);
    let moved = advance(&mut engine, &list, &[confirm, down], 0.0);
    assert_eq!(moved.activations, ["a"]);
    engine.release_repeat();
    let held = advance(&mut engine, &list, &[], 0.35);
    assert!(held.activations.is_empty(), "never the button moved to");
}
