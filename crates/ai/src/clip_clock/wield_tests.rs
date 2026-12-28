// Real rig/clip fixtures drive the existing begin/settle clock seam directly;
// canonical switch ownership and timer integration are tested by their caller.
use super::*;
use crate::clip_clock::{self, ClipSource, WieldEvent};

fn wield_graph(event: Option<&str>) -> BehaviorGraphDescriptor {
    let action = match event {
        Some(event) => ActionVerb::wield_at("rifle", event),
        None => ActionVerb::wield("rifle"),
    };
    clip_graph(
        "draw",
        vec![
            ("draw", act("draw", Some(action))),
            ("idle", act("idle", None)),
        ],
        vec![],
        vec![],
    )
}

fn wield_scene(spec: ClipSpec, event: Option<&str>) -> (Scene, EntityId) {
    let resolved = spec.resolved;
    let mut scene = Scene::new(vec![spec]);
    let graph = wield_graph(event);
    let enemy = scene.spawn(0, &graph, "draw");
    if resolved {
        scene.switch(enemy, "draw");
    }
    (scene, enemy)
}

fn advance(
    scene: &Scene,
    enemy: EntityId,
    brain: &mut BrainComponent,
    entry: bool,
    event: &str,
) -> WieldEvent {
    let source = ClipSource {
        registry: &scene.reg,
        clips: Some(&scene.clips),
        id: enemy,
    };
    clip_clock::begin_tick(brain, &source, DT);
    let entry = entry.then_some(0);
    assert_eq!(
        clip_clock::settle(brain, &source, entry, TravelVariant::Base, 1),
        clip_clock::Moment::Untimed
    );
    clip_clock::wield_event(brain, &source, 0, event)
}

#[test]
fn npc_equipment_wield_clip_event_zero_reads_entry_window_without_attack_latches() {
    for explicit in [false, true] {
        let (scene, enemy) = wield_scene(
            one_shot("draw", 1.0, &[("swap", 0.0)]),
            explicit.then_some("swap"),
        );
        let mut brain = scene.brain(enemy);
        assert_eq!(
            advance(&scene, enemy, &mut brain, true, "swap"),
            WieldEvent::Reached
        );
        assert!(!brain.clip_clock.moment_open);
        assert!(!brain.clip_clock.moment_timed);
        assert!(!brain.clip_clock.release_resolved);
        assert!(!brain.attack_turns.holds_any());
        let before = brain.clip_clock.clone();
        let source = ClipSource {
            registry: &scene.reg,
            clips: Some(&scene.clips),
            id: enemy,
        };
        let allocations = AllocSnapshot::arm();
        assert_eq!(
            clip_clock::wield_event(&brain, &source, 0, "swap"),
            WieldEvent::Reached
        );
        assert_eq!(
            allocations.allocs_since(),
            0,
            "a Wield clip read allocates nothing"
        );
        assert_eq!(
            brain.clip_clock, before,
            "reading a swap never mutates the attack clock"
        );
        // Production clears the owned source at `Reached`; only a later entry
        // sharing this state reads the instance again.
        assert_eq!(
            advance(&scene, enemy, &mut brain, false, "swap"),
            WieldEvent::Unavailable,
            "a one-shot window opening past the event cannot time a swap: timer fallback"
        );
    }
}

#[test]
fn npc_equipment_wield_clip_uses_previous_pose_rate_and_preserves_late_restart_zero() {
    // The swap sits at 0.2 s; tick k advances 1/60 s times the rate drawn
    // before it. At 0.5, tick k reaches k/120 s: tick 24. Switching to 1.5
    // after tick 12 (0.1 s) adds 1/40 s a tick, reaching 0.2 s on tick 16.
    for (change_rate, expected) in [(false, 24), (true, 16)] {
        let (mut scene, enemy) = wield_scene(one_shot("draw", 1.0, &[("swap", 0.2)]), None);
        let mut brain = scene.brain(enemy);
        assert_eq!(
            advance(&scene, enemy, &mut brain, true, "swap"),
            WieldEvent::Pending
        );
        let mut reached = Vec::new();
        for tick in 1..=40 {
            scene.set_rate(enemy, if change_rate && tick > 12 { 1.5 } else { 0.5 });
            if advance(&scene, enemy, &mut brain, false, "swap") == WieldEvent::Reached {
                reached.push(tick);
            }
        }
        assert_eq!(
            reached,
            [expected],
            "dt multiplies the rate actually drawn on the prior pose"
        );
    }
    let (scene, enemy) = wield_scene(one_shot("draw", 1.0, &[("swap", 0.0)]), None);
    let mut brain = scene.brain(enemy);
    assert_eq!(
        advance(&scene, enemy, &mut brain, true, "swap"),
        WieldEvent::Reached
    );
    assert_eq!(
        advance(&scene, enemy, &mut brain, false, "swap"),
        WieldEvent::Unavailable,
        "a one-shot already past its event falls back to the timer until a restart"
    );
    clip_clock::redrawn(&mut brain.clip_clock, enemy);
    assert!(brain.clip_clock.late_restart);
    assert_eq!(
        advance(&scene, enemy, &mut brain, false, "swap"),
        WieldEvent::Reached
    );
}

#[test]
fn npc_equipment_wield_clip_loop_windows_follow_the_drawn_instance_phase() {
    const DURATION: f32 = 0.4;
    const EVENT: f32 = 0.1;
    const TICKS: usize = 100;
    let (scene, enemy) = wield_scene(looping("draw", DURATION, &[("swap", EVENT)]), None);
    let mut brain = scene.brain(enemy);
    let mut reached = Vec::new();
    for tick in 0..TICKS {
        if advance(&scene, enemy, &mut brain, tick == 0, "swap") == WieldEvent::Reached {
            reached.push(tick);
        }
    }
    let phase = instance_phase(enemy.to_raw(), DURATION);
    assert_eq!(reached, loop_pass_ticks(phase, EVENT, DURATION, TICKS));
    assert!(
        reached.len() > 2,
        "the fixture crosses several real loop passes"
    );
    assert!(
        !brain.clip_clock.moment_timed,
        "no attack moment latch is reused for a wield"
    );
}

#[test]
fn npc_equipment_wield_clip_missing_event_owner_or_clip_uses_timer_fallback() {
    for spec in [one_shot("draw", 1.0, &[]), unresolved("draw")] {
        let (scene, enemy) = wield_scene(spec, None);
        let mut brain = scene.brain(enemy);
        assert_eq!(
            advance(&scene, enemy, &mut brain, true, "swap"),
            WieldEvent::Unavailable
        );
    }
    let (scene, enemy) = wield_scene(one_shot("draw", 1.0, &[("swap", 0.5)]), None);
    let mut brain = scene.brain(enemy);
    assert_eq!(
        advance(&scene, enemy, &mut brain, true, "swap"),
        WieldEvent::Pending
    );
    let source = ClipSource {
        registry: &scene.reg,
        clips: Some(&scene.clips),
        id: enemy,
    };
    // The graph has one root layer, so depth 1 holds no `wield` owner.
    assert_eq!(
        clip_clock::wield_event(&brain, &source, 1, "swap"),
        WieldEvent::Unavailable
    );
    brain.clip_clock.state = None;
    assert_eq!(
        clip_clock::wield_event(&brain, &source, 0, "swap"),
        WieldEvent::Unavailable
    );
    brain.enter_activity_at(0, graph_activity_index(&brain.graph, "idle").unwrap());
    assert_eq!(
        clip_clock::wield_event(&brain, &source, 0, "swap"),
        WieldEvent::Unavailable
    );
}

#[test]
fn npc_equipment_wield_clip_pending_redraw_holds_even_past_the_event() {
    for (event, ticks, unheld) in [
        (0.5, 0, WieldEvent::Pending),
        (0.0, 1, WieldEvent::Unavailable),
    ] {
        let (scene, enemy) = wield_scene(one_shot("draw", 1.0, &[("swap", event)]), None);
        let mut brain = scene.brain(enemy);
        let mut read = advance(&scene, enemy, &mut brain, true, "swap");
        for _ in 0..ticks {
            read = advance(&scene, enemy, &mut brain, false, "swap");
        }
        assert_eq!(read, unheld, "fixture: event={event}");
        let source = ClipSource {
            registry: &scene.reg,
            clips: Some(&scene.clips),
            id: enemy,
        };
        brain.clip_clock.redraw = true;
        assert_eq!(
            clip_clock::wield_event(&brain, &source, 0, "swap"),
            WieldEvent::Pending,
            "a held drop's redraw starts the clip over, so the swap waits for it: event={event}"
        );
    }
}

// Regression: a second wield entered on a tracked one-shot past its event
// read `Pending` forever, so its expired lower never swapped.
#[test]
fn npc_equipment_wield_clip_second_wield_entered_past_shared_one_shot_event_is_unavailable() {
    let mut graph = wield_graph(None);
    graph.envelope.activities.insert(
        "draw_pistol".into(),
        act("draw", Some(ActionVerb::wield("pistol"))),
    );
    let mut scene = Scene::new(vec![one_shot("draw", 1.0, &[("swap", 0.1)])]);
    let enemy = scene.spawn(0, &graph, "draw");
    scene.switch(enemy, "draw");
    let mut brain = scene.brain(enemy);
    let mut reached = Vec::new();
    for tick in 0..10 {
        if advance(&scene, enemy, &mut brain, tick == 0, "swap") == WieldEvent::Reached {
            reached.push(tick);
        }
    }
    // Tick k reaches k/60 s, so the 0.1 s event falls on tick 6.
    assert_eq!(reached, [6], "fixture: the first wield reaches the event");
    let index = graph_activity_index(&brain.graph, "draw_pistol").unwrap();
    assert!(brain.enter_activity_at(0, index));
    assert_eq!(
        advance(&scene, enemy, &mut brain, true, "swap"),
        WieldEvent::Unavailable,
        "the shared clip already passed the event, so the lower's timer ends the lower"
    );
    assert_eq!(
        brain.clip_clock.state.as_deref(),
        Some("draw"),
        "activities sharing a state share its clip"
    );
    assert!(
        brain.clip_clock.time > 0.1,
        "the entry did not restart the clip"
    );
}

#[test]
fn npc_equipment_wield_clip_warns_explicit_missing_events_once_default_swap_stays_silent() {
    let capture = LogCapture::start();
    let mut scene = Scene::new(vec![
        one_shot("draw", 1.0, &[]),
        one_shot("draw_left", 1.0, &[]),
    ]);
    let default = wield_graph(None);
    let explicit = wield_graph(Some("drawn"));
    let first = scene.spawn(0, &explicit, "draw");
    let second = scene.spawn(1, &explicit, "draw");
    let mut warned = HashSet::new();
    clip_clock::warn_unclipped_moments(
        &default,
        &|_| false,
        &scene.reg,
        &scene.clips,
        first,
        DT,
        &mut warned,
    );
    assert!(
        capture
            .records()
            .iter()
            .all(|record| record.level != Level::Warn)
    );
    for enemy in [first, second, first] {
        clip_clock::warn_unclipped_moments(
            &explicit,
            &|_| false,
            &scene.reg,
            &scene.clips,
            enemy,
            DT,
            &mut warned,
        );
    }
    let warnings: Vec<_> = capture
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Warn)
        .collect();
    assert_eq!(
        warnings.len(),
        2,
        "one warning for each class/state/event, never each entity"
    );
    for state in ["draw", "draw_left"] {
        capture.assert_logged_once(Level::Warn, &format!("`brute` animation state `{state}`: clip `{state}_clip` has no such event, so wield event `drawn`"));
    }
    assert!(
        warnings
            .iter()
            .all(|record| record.message.contains("lower timer"))
    );
}
