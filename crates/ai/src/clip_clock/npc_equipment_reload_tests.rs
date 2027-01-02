// Descriptor-generation changes through actual AI ticks. Staged-commit tests
// separately prove which removed descriptors survive visual deferral.
use super::*;
use std::sync::Arc;

fn tick_reload(scene: &mut Scene, generation: u64) -> AiTickResult {
    tick_reload_run(scene, generation, None)
}

fn tick_reload_run(scene: &mut Scene, generation: u64, run: Option<AiRun>) -> AiTickResult {
    let schedule = |_| run.expect("scheduled run");
    run_ai_tick_with_navigation_and_impact(
        &mut scene.reg,
        &mut scene.runtime,
        DT,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &scene.descriptors,
            descriptor_generation: generation,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: Some(&scene.clips),
            schedule: if run.is_some() {
                AiSchedule::scheduled(&schedule)
            } else {
                Default::default()
            },
            cpu: None,
        },
        |_| {},
    )
}

#[test]
fn npc_equipment_reload_missing_incoming_cancels_lower_and_raise_keeps_names_and_hand() {
    for raising in [false, true] {
        let graph = switch_graph(Some("drawn"), true);
        let event = if raising { 0.0 } else { 0.8 };
        let (mut scene, enemy) = switch_scene(&graph, &[("drawn", event)], 1000, 1000, false);
        scene.tick();
        assert_eq!(
            phase(&scene, enemy),
            Some(if raising {
                NpcEquipmentSwitchPhase::Raising
            } else {
                NpcEquipmentSwitchPhase::Lowering
            })
        );
        let expected_hand = hand(&scene, enemy).to_owned();
        let old_names = scene
            .reg
            .npc_equipment(enemy)
            .unwrap()
            .items()
            .carried_weapons
            .clone();
        scene
            .descriptors
            .retain(|descriptor| descriptor.canonical_name.as_deref() != Some(NEXT));
        tick_reload(&mut scene, 1);
        assert_eq!(phase(&scene, enemy), None);
        assert_eq!(hand(&scene, enemy), expected_hand);
        assert_eq!(
            scene
                .reg
                .npc_equipment(enemy)
                .unwrap()
                .items()
                .carried_weapons,
            old_names
        );
        assert!(scene.runtime.weapons.weapon(enemy, NEXT).is_none());
        if !raising {
            assert_eq!(
                scene.runtime.weapons.weapon(enemy, FIRST).unwrap().state,
                WieldableState::Idle
            );
        }
    }
}

#[test]
fn npc_equipment_reload_missing_outgoing_swaps_next_tick_even_before_clip_event() {
    for clipped in [false, true] {
        let graph = switch_graph(Some("drawn"), clipped);
        let (mut scene, enemy) = switch_scene(&graph, &[("drawn", 0.8)], 1000, 100, false);
        if !clipped {
            assert!(scene.reg.begin_npc_equipment_switch(enemy, NEXT, None));
        }
        scene.tick();
        assert_eq!(
            phase(&scene, enemy),
            Some(NpcEquipmentSwitchPhase::Lowering)
        );
        assert_eq!(hand(&scene, enemy), FIRST);
        assert_eq!(
            scene
                .reg
                .npc_equipment(enemy)
                .unwrap()
                .switch()
                .unwrap()
                .source
                .is_some(),
            clipped,
            "only the graph-started switch owns the draw clip"
        );
        scene
            .descriptors
            .retain(|descriptor| descriptor.canonical_name.as_deref() != Some(FIRST));
        tick_reload(&mut scene, 1);
        assert_eq!(hand(&scene, enemy), NEXT);
        assert_eq!(phase(&scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
        assert!(scene.runtime.weapons.weapon(enemy, FIRST).is_none());
        assert!(scene.reg.npc_equipment(enemy).unwrap().carries(FIRST));
        if clipped {
            assert!(
                scene.brain(enemy).clip_clock.time < 0.8,
                "the clip event did not cause the swap"
            );
        }
    }
}

#[test]
fn npc_equipment_reload_live_alias_repoints_weapon_and_mode_without_reseating_native_brain() {
    let attack = serde_json::from_value(serde_json::json!({"weapon":FIRST})).unwrap();
    let mut graph = clip_graph(
        "idle",
        vec![
            ("idle", act("idle", None)),
            ("shoot", act("idle", Some(untimed("shot")))),
        ],
        vec![],
        vec![("shot", attack)],
    );
    // A mark retains the same token across shots and this reload; an unmarked
    // shot would spend defaultToken's refresh and make the next tick ineligible.
    graph
        .envelope
        .activities
        .get_mut("shoot")
        .unwrap()
        .attack_turn = Some("shot".into());
    let mut scene = Scene::new(vec![one_shot("idle", 1.0, &[])]);
    let first = projectile_weapon_descriptor(FIRST, 20.0, 1.0, 0.0);
    let mut next = projectile_weapon_descriptor(NEXT, 30.0, 2.0, 0.0);
    next.weapon.as_mut().unwrap().modes = serde_json::from_value(serde_json::json!([
        {"name":"long","rangeScale":1.5}
    ]))
    .unwrap();
    let mut owner = first.clone();
    owner.canonical_name = Some(CLASS.into());
    owner.weapon = None;
    owner.behavior = Some(Arc::new(graph.clone()));
    scene.descriptors = vec![first, next, owner];
    let enemy = scene.spawn(0, &graph, "shoot");
    let retained = scene.brain(enemy).graph;
    // Allow its entry tick to pass, then prove the original physical gun fires.
    let mut original_shot = false;
    for _ in 0..3 {
        original_shot |= tick_reload(&mut scene, 0)
            .projectile_spawns
            .iter()
            .any(|shot| shot.descriptor_class.contains(FIRST));
    }
    assert!(original_shot);
    assert_eq!(scene.brain(enemy).activity_attack_count(0), Some(1));
    // A legitimate new entry, before the edit, reopens the one-strike latch.
    // Keep the target on the same bearing, beyond FIRST's range but inside
    // NEXT/long's range, so the pre-edit control cannot spend this entry.
    let origin = scene
        .reg
        .get_component::<Transform>(enemy)
        .unwrap()
        .position;
    let mut target = *scene.reg.get_component::<Transform>(scene.pawn).unwrap();
    target.position = origin + (target.position - origin).normalize() * 30.0;
    scene.reg.set_component(scene.pawn, target).unwrap();
    scene.enter(enemy, "shoot");
    assert_eq!(scene.brain(enemy).activity_attack_count(0), Some(0));
    assert!(tick_reload(&mut scene, 0).projectile_spawns.is_empty());
    assert_eq!(scene.brain(enemy).activity_attack_count(0), Some(0));
    assert!(scene.brain(enemy).attack_turns.holds_any());
    let live = Arc::make_mut(
        scene
            .descriptors
            .last_mut()
            .unwrap()
            .behavior
            .as_mut()
            .unwrap(),
    );
    let attack = live.attacks.get_mut("shot").unwrap();
    attack.weapon = Some(NEXT.into());
    attack.mode = Some("long".into());
    let result = tick_reload(&mut scene, 1);
    assert!(
        result
            .projectile_spawns
            .iter()
            .any(|shot| shot.descriptor_class.contains(NEXT))
    );
    assert!(Arc::ptr_eq(&retained, &scene.brain(enemy).graph));
    assert_eq!(scene.state(enemy), "shoot");
    assert!(scene.runtime.weapons.weapon(enemy, FIRST).is_none());
    assert_eq!(
        scene
            .runtime
            .weapons
            .weapon(enemy, NEXT)
            .unwrap()
            .applied_mode,
        Some(0)
    );
    let resolved = scene
        .runtime
        .programs
        .get(enemy)
        .unwrap()
        .resolved_projectile_attack("shot")
        .unwrap();
    assert_eq!(resolved.canonical_weapon_name(), NEXT);
    assert_eq!(resolved.range(), 45.0);

    // An invalid live mode must not silently keep the retained weapon or mode.
    Arc::make_mut(
        scene
            .descriptors
            .last_mut()
            .unwrap()
            .behavior
            .as_mut()
            .unwrap(),
    )
    .attacks
    .get_mut("shot")
    .unwrap()
    .mode = Some("missing".into());
    assert!(tick_reload(&mut scene, 2).projectile_spawns.is_empty());
    assert!(!scene.brain(enemy).attack_turns.holds_any());
    assert_eq!(scene.state(enemy), "idle");
    // Deleting the alias restores the retained reference; new aliases do not seat it.
    let live = Arc::make_mut(
        scene
            .descriptors
            .last_mut()
            .unwrap()
            .behavior
            .as_mut()
            .unwrap(),
    );
    live.attacks.clear();
    live.attacks.insert(
        "new_alias".into(),
        serde_json::from_value(serde_json::json!({"weapon":NEXT})).unwrap(),
    );
    tick_reload(&mut scene, 3);
    let program = scene.runtime.programs.get(enemy).unwrap();
    assert_eq!(
        program
            .resolved_projectile_attack("shot")
            .unwrap()
            .canonical_weapon_name(),
        FIRST
    );
    assert!(program.resolved_projectile_attack("new_alias").is_none());
    assert!(Arc::ptr_eq(&retained, &scene.brain(enemy).graph));
}

#[test]
fn npc_equipment_reload_captured_raise_and_recovery_survive_new_future_durations() {
    let graph = switch_graph(None, false);
    let (mut scene, enemy) = switch_scene(&graph, &[], 50, 50, false);
    tick_reload(&mut scene, 0);
    seed_resources(&mut scene, enemy, 50.0, 1000.0);
    assert!(scene.reg.begin_npc_equipment_switch(enemy, NEXT, None));
    for _ in 0..3 {
        tick_reload(&mut scene, 0);
    }
    assert_eq!(hand(&scene, enemy), NEXT);
    assert_eq!(phase(&scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
    for descriptor in &mut scene.descriptors {
        if let Some(weapon) = descriptor.weapon.as_mut() {
            weapon.lower_ms = 1000;
            weapon.raise_ms = 1000;
        }
    }
    for _ in 0..3 {
        tick_reload(&mut scene, 1);
    }
    assert_eq!(
        phase(&scene, enemy),
        None,
        "captured 50ms raise survives reload"
    );
    assert!(
        (recovery(&scene, enemy, NEXT) - 950.0).abs() < 0.01,
        "owed recovery is retained and counts down while raising"
    );
    assert!(scene.reg.begin_npc_equipment_switch(enemy, FIRST, None));
    for _ in 0..3 {
        tick_reload(&mut scene, 1);
    }
    assert_eq!(hand(&scene, enemy), NEXT);
    assert_eq!(
        phase(&scene, enemy),
        Some(NpcEquipmentSwitchPhase::Lowering),
        "future lower uses the new 1000ms duration"
    );
}

fn set_timing(scene: &mut Scene, name: &str, lower_ms: u32, raise_ms: u32) {
    let weapon = scene
        .descriptors
        .iter_mut()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
        .and_then(|descriptor| descriptor.weapon.as_mut())
        .expect("the scene carries that weapon");
    weapon.lower_ms = lower_ms;
    weapon.raise_ms = raise_ms;
}

fn assert_raising(scene: &Scene, enemy: EntityId, name: &str, raise_ms: u32) {
    assert_eq!(hand(scene, enemy), name);
    assert_eq!(phase(scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
    let weapon = scene.runtime.weapons.weapon(enemy, name).unwrap();
    assert_eq!(weapon.state, WieldableState::Raising);
    assert_eq!(weapon.state_total_ms, raise_ms);
}

fn latched_raise(scene: &Scene, enemy: EntityId) -> Option<u32> {
    scene
        .reg
        .npc_equipment(enemy)
        .unwrap()
        .switch()
        .expect("a switch is running")
        .raise_ms
}

#[test]
fn baseline_reload_mid_lower_keeps_the_latched_pair() {
    let graph = switch_graph(None, false);
    let (mut scene, enemy) = switch_scene(&graph, &[], 50, 50, false);
    tick_reload(&mut scene, 0);
    assert!(scene.reg.begin_npc_equipment_switch(enemy, NEXT, None));
    tick_reload(&mut scene, 0);
    set_timing(&mut scene, FIRST, 1000, 200);
    set_timing(&mut scene, NEXT, 100, 1000);
    tick_reload(&mut scene, 1);
    assert_eq!(hand(&scene, enemy), FIRST);
    assert_eq!(
        phase(&scene, enemy),
        Some(NpcEquipmentSwitchPhase::Lowering)
    );
    tick_reload(&mut scene, 1);
    assert_raising(&scene, enemy, NEXT, 50);
    for _ in 0..3 {
        tick_reload(&mut scene, 1);
    }
    assert_eq!(
        phase(&scene, enemy),
        None,
        "the latched 50 ms raise ended on its third tick"
    );
    assert!(scene.reg.begin_npc_equipment_switch(enemy, FIRST, None));
    for _ in 0..5 {
        tick_reload(&mut scene, 1);
        assert_eq!(hand(&scene, enemy), NEXT);
    }
    tick_reload(&mut scene, 1);
    assert_raising(&scene, enemy, FIRST, 200);
}

#[test]
fn clip_swap_keeps_the_latched_raise() {
    // `drawn` at 0.1 s swaps on tick 6, long after the 50 ms lower expired.
    let graph = switch_graph(Some("drawn"), true);
    let (mut scene, enemy) = switch_scene(&graph, &[("drawn", 0.1)], 50, 50, false);
    tick_reload(&mut scene, 0);
    assert_eq!(latched_raise(&scene, enemy), Some(50));
    set_timing(&mut scene, NEXT, 1000, 1000);
    for _ in 1..6 {
        tick_reload(&mut scene, 1);
        assert_eq!(hand(&scene, enemy), FIRST);
    }
    tick_reload(&mut scene, 1);
    assert_raising(&scene, enemy, NEXT, 50);
    assert_eq!(latched_raise(&scene, enemy), None, "taken at the swap");
    for _ in 0..3 {
        tick_reload(&mut scene, 1);
    }
    assert_eq!(phase(&scene, enemy), None);
}

#[test]
fn npc_equipment_reload_retarget_relatches_the_raise_under_the_running_lower() {
    let graph = switch_graph(None, false);
    let (mut scene, enemy) = switch_scene(&graph, &[], 100, 50, true);
    // The third weapon is carried in hand here, not built in.
    scene
        .descriptors
        .last_mut()
        .unwrap()
        .mesh
        .as_mut()
        .unwrap()
        .mounts = None;
    set_timing(&mut scene, BUILTIN, 900, 300);
    tick_reload(&mut scene, 0);
    assert!(scene.reg.begin_npc_equipment_switch(enemy, NEXT, None));
    tick_reload(&mut scene, 0);
    assert_eq!(latched_raise(&scene, enemy), Some(50));
    tick_reload(&mut scene, 0);
    assert!(scene.reg.begin_npc_equipment_switch(enemy, BUILTIN, None));
    for _ in 2..5 {
        tick_reload(&mut scene, 0);
        assert_eq!(latched_raise(&scene, enemy), Some(300));
        assert_eq!(hand(&scene, enemy), FIRST);
    }
    tick_reload(&mut scene, 0);
    assert_raising(&scene, enemy, BUILTIN, 300);
    // Cancelled mid-raise: the record and the raise's share go together.
    tick_reload(&mut scene, 0);
    scene.reg.cancel_npc_equipment_switch(enemy);
    tick_reload(&mut scene, 0);
    assert_eq!(phase(&scene, enemy), None);
    let weapon = scene.runtime.weapons.weapon(enemy, BUILTIN).unwrap();
    assert_eq!(weapon.state, WieldableState::Idle);
    assert_eq!(weapon.shown_cooldown_ms(), 0.0);
}

#[test]
fn npc_equipment_reload_mode_projectile_removal_cancels_inflight_burst_before_next_decide() {
    let attack =
        serde_json::from_value(serde_json::json!({"weapon":FIRST,"mode":"burst"})).unwrap();
    let mut graph = clip_graph(
        "idle",
        vec![
            ("idle", act("idle", None)),
            ("shoot", act("draw", Some(untimed("shot")))),
        ],
        vec![],
        vec![("shot", attack)],
    );
    graph
        .envelope
        .activities
        .get_mut("shoot")
        .unwrap()
        .attack_turn = Some("shot".into());
    graph.attacks.insert(
        "other".into(),
        serde_json::from_value(serde_json::json!({"weapon":FIRST,"mode":"other"})).unwrap(),
    );
    let (mut scene, enemy) = switch_scene(&graph, &[], 50, 50, false);
    let carried_before = scene.reg.npc_equipment(enemy).unwrap().items().clone();
    let descriptor = scene
        .descriptors
        .iter_mut()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(FIRST))
        .unwrap()
        .weapon
        .as_mut()
        .unwrap();
    let projectile = descriptor.projectile.take().unwrap();
    descriptor.resolution = postretro_foundation::ResolutionMode::Hitscan;
    descriptor.modes = serde_json::from_value(serde_json::json!([{
        "name":"burst", "projectile":projectile.clone(),
        "primary":{"trigger":"press","recoveryMs":100,
            "steps":[{"kind":"shot"},{"kind":"wait","durationMs":50},{"kind":"shot"}]}
    }, {"name":"other", "projectile":projectile}]))
    .unwrap();
    scene.enter(enemy, "shoot");
    let mut first_shots = 0;
    for _ in 0..4 {
        first_shots += tick_reload(&mut scene, 0).projectile_spawns.len();
        if first_shots > 0 {
            break;
        }
    }
    assert_eq!(
        first_shots, 1,
        "the modal projectile attack actually starts"
    );
    assert!(
        scene
            .runtime
            .weapons
            .weapon(enemy, FIRST)
            .unwrap()
            .state
            .activation_cursor()
            .is_some(),
        "the second burst shot remains in flight at reload"
    );
    assert!(scene.brain(enemy).attack_turns.holds_any());
    scene
        .descriptors
        .iter_mut()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(FIRST))
        .unwrap()
        .weapon
        .as_mut()
        .unwrap()
        .modes[0]
        .projectile = None;
    assert!(
        tick_reload_run(&mut scene, 1, Some(AiRun::RunDormant { decide: false }))
            .projectile_spawns
            .is_empty()
    );
    assert_eq!(
        scene.state(enemy),
        "shoot",
        "non-decide tick retains graph seating"
    );
    assert!(
        scene
            .runtime
            .weapons
            .weapon(enemy, FIRST)
            .unwrap()
            .state
            .activation_cursor()
            .is_none(),
        "no unavailable activation survives to apply"
    );
    for _ in 0..4 {
        assert!(
            tick_reload_run(&mut scene, 1, Some(AiRun::RunDormant { decide: false }))
                .projectile_spawns
                .is_empty(),
            "the old burst's second shot never applies"
        );
    }
    assert!(
        tick_reload_run(&mut scene, 1, Some(AiRun::RunDormant { decide: true }))
            .projectile_spawns
            .is_empty()
    );
    assert_eq!(scene.state(enemy), "idle");
    assert!(!scene.brain(enemy).attack_turns.holds_any());
    assert!(scene.brain(enemy).attack_turns.request.is_none());
    assert_eq!(
        scene.reg.npc_equipment(enemy).unwrap().items(),
        &carried_before
    );
    let program = scene.runtime.programs.get(enemy).unwrap();
    assert!(!program.attack_available("shot"));
    assert!(
        program.attack_available("other"),
        "the same carried weapon's other projectile mode stays available"
    );
}
