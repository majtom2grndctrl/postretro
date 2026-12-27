// An NPC whose target is gone mid-attack: what of the attack goes on, and when
// it takes another.
// See: context/lib/entity_model.md §7c

use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Gone {
    Disconnected,
    Respawned,
}

fn lose(scene: &mut Scene, how: Gone) {
    let pawn = scene.pawn;
    match how {
        Gone::Disconnected => scene.reg.despawn(pawn).unwrap(),
        Gone::Respawned => {
            respawn_in_place(&mut scene.reg, pawn);
            place(scene, pawn, AWAY + Vec3::X * 20.0);
        }
    }
}

// P41: in the tell. It returns to its rest having fired nothing, and only there
// takes the other.
#[test]
fn a_target_lost_in_the_tell_is_not_replaced_before_its_rest() {
    for form in FORMS {
        for how in [Gone::Disconnected, Gone::Respawned] {
            let label = format!("{form:?}, {how:?}");
            let (mut scene, enemy, other) = telegraphed(form);
            reach(&mut scene, enemy, TELL);
            place(&mut scene, other, BESIDE_IT);
            lose(&mut scene, how);
            let steps = to_rest(&mut scene, enemy);
            // A respawn ends the turn as the tick begins, a disconnect in it.
            let ticks = if how == Gone::Respawned { 1 } else { 2 };
            assert_eq!(steps.len(), ticks, "{label}: {steps:?}");
            assert_eq!(steps[0].target, None, "{label}: not replaced");
            assert!(steps.iter().all(|step| step.fired == 0), "{label}");
            step(&mut scene, enemy);
            assert_eq!(target(&scene, enemy), Some(other), "{label}");
        }
    }
}

// P41: in the burst, which ends without its target; the release and recovery
// play out with nobody in its place.
#[test]
fn a_target_lost_mid_burst_is_not_replaced_before_the_attack_ends() {
    for how in [Gone::Disconnected, Gone::Respawned] {
        let (mut scene, enemy, other) = telegraphed(Form::Burst);
        reach(&mut scene, enemy, RELEASE);
        place(&mut scene, other, BESIDE_IT);
        while step(&mut scene, enemy).fired == 0 {
            assert_eq!(scene.state(enemy), RELEASE, "fixture: it fires in it");
        }
        lose(&mut scene, how);
        let steps = to_rest(&mut scene, enemy);
        assert!(steps.iter().all(|step| step.fired == 0), "{how:?}: cut");
        assert!(
            steps.iter().all(|step| step.target.is_none()),
            "{how:?}: {steps:?}"
        );
        assert!(steps.iter().any(|step| step.state == RECOVER), "{how:?}");
        assert_eq!(step(&mut scene, enemy).target, Some(other), "{how:?}");
    }
}

// P47: between the release's start and its moment. A swing whose attack draws
// from a budget keeps its turn for the moment, strikes the bystander once, and
// starts its cooldown; a shot has nobody to go to and whiffs into its own.
#[test]
fn a_release_whose_target_goes_before_its_moment_still_swings_and_never_shoots() {
    for form in FORMS {
        for how in [Gone::Disconnected, Gone::Respawned] {
            let label = format!("{form:?}, {how:?}");
            let (mut scene, enemy, other) = telegraphed(form);
            let mut brain = scene.brain(enemy);
            let mut graph = (*brain.graph).clone();
            if form == Form::Swing {
                graph.attacks.get_mut(SLAM).unwrap().cooldown_ms = Some(3000.0);
                brain.graph = std::sync::Arc::new(graph);
                scene.reg.set_component(enemy, brain).unwrap();
            }
            one_token(&mut scene, 1);
            draw_token_zero(&mut scene, enemy, SLAM);
            reach(&mut scene, enemy, RELEASE);
            place(&mut scene, other, BESIDE_IT);
            for _ in 0..5 {
                scene.tick();
            }
            lose(&mut scene, how);
            let mut steps = Vec::new();
            while steps.last().is_none_or(|step: &Step| step.state == RELEASE) {
                steps.push(step(&mut scene, enemy));
            }
            // The gun's recovery, 300 ms, or the swing's own.
            let left = cooldown(&scene, enemy, SLAM);
            let full = if form == Form::Swing { 3000.0 } else { 300.0 };
            assert!((full - 40.0..=full).contains(&left), "{label}: {left}");
            steps.extend(to_rest(&mut scene, enemy));
            let fired: Vec<usize> = (0..steps.len()).filter(|&at| steps[at].fired > 0).collect();
            assert!(
                steps.iter().all(|step| step.target.is_none()),
                "{label}: {steps:?}"
            );
            let swings = form == Form::Swing;
            // Entered on tick 0, struck at 0.5 s.
            assert_eq!(fired, if swings { vec![24] } else { vec![] }, "{label}");
            let expected = if swings { 100.0 - DAMAGE } else { 100.0 };
            assert_eq!(health(&scene, other), expected, "{label}");
        }
    }
}

// P47 on a repeating release: its one turn serves the passes left as well, each
// striking whoever stands there.
#[test]
fn a_repeating_release_whose_target_goes_swings_its_passes_left_on_one_turn() {
    let clip = ClipSpec {
        looping: true,
        ..one_shot("attack_jab", 0.15, &[("hit", 0.05)])
    };
    let (mut scene, enemy) = release_of(3, clip, hit_jab(), swinging(1000.0, claw(json!({}))));
    one_token(&mut scene, 1);
    draw_token_zero(&mut scene, enemy, JAB);
    let pawn = scene.pawn;
    let other = second_player(&mut scene, Vec3::new(1.6, 0.0, -0.9));
    let (mut hits, mut grants) = (Vec::new(), std::collections::BTreeSet::new());
    for tick in 0..40 {
        if hits.len() == 1 && scene.reg.exists(pawn) {
            assert_eq!(target(&scene, enemy), Some(pawn), "fixture: its target");
            scene.reg.despawn(pawn).unwrap();
        }
        let before = health(&scene, other);
        scene.tick();
        if health(&scene, other) < before {
            hits.push(tick);
        }
        let brain = scene.brain(enemy);
        grants.extend(brain.attack_turns.held().map(|turn| turn.granted_tick));
    }
    assert_eq!(hits.len(), 3, "every pass: {hits:?}");
    assert_eq!(grants.len(), 1, "on one grant: {grants:?}");
}

// A killed target still lying there stays the target, so the attack plays out on
// it: no shot goes to anyone else, and the other player is taken only once the
// attack is over.
#[test]
fn a_target_killed_mid_attack_is_not_replaced_before_it_ends() {
    for form in FORMS {
        for phase in [TELL, RELEASE, RECOVER] {
            let label = format!("{form:?}, `{phase}`");
            let (mut scene, enemy, other) = telegraphed(form);
            let first = scene.pawn;
            reach(&mut scene, enemy, phase);
            place(&mut scene, other, NEARER);
            let mut dead = scene
                .reg
                .get_component::<HealthComponent>(first)
                .unwrap()
                .clone();
            dead.current = 0.0;
            scene.reg.set_component(first, dead).unwrap();
            let steps = to_rest(&mut scene, enemy);
            assert!(
                steps.iter().all(|step| step.target != Some(other)),
                "{label}: {steps:?}"
            );
            if form != Form::Swing {
                assert!(steps.iter().all(|step| step.fired == 0), "{label}");
            }
            assert_eq!(step(&mut scene, enemy).target, Some(other), "{label}");
        }
    }
}
