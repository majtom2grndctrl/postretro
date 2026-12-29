// The strike table resolved from loaded clips: what times each strike, what its
// row says did, and what is warned of.
// See: context/lib/entity_model.md §Components (Weapon activations)

use log::Level;
use postretro_entities::data_descriptors::EntityTypeDescriptor;
use postretro_foundation::StrikeTimingRow;
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::test_models::{Mark, add_marked_model, add_model};
use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, mesh_descriptor,
};

const VIEW: &str = "models/blade/view.gltf";

/// The blade's model: a clip with a span, one with only a point, one with none.
fn models() -> HitZoneStore {
    let mut models = HitZoneStore::new();
    let clips = [
        ("slash", 0.4004, Some((0.1204, Some(0.2006)))),
        ("point", 0.5, Some((0.2, None))),
        ("bare", 0.7, None),
        ("late", 0.9, Some((0.1, Some(0.4)))),
        ("later", 0.9, Some((0.1, Some(0.7)))),
    ];
    add_model(&mut models, VIEW, 1, &clips);
    models
}

/// A strike on view clip `clip`, with `fields` over its name and arc.
fn strike(clip: &str, fields: Value) -> Value {
    let mut strike =
        json!({ "kind": "strike", "name": "cut", "arc": 90, "view": { "clip": clip } });
    let fields = fields.as_object().unwrap().clone();
    strike.as_object_mut().unwrap().extend(fields);
    strike
}

fn action(steps: Vec<Value>) -> Value {
    json!({ "trigger": "press", "recoveryMs": 700, "steps": steps })
}

fn weapon(name: &str, viewmodel: Option<&str>, primary: Value) -> EntityTypeDescriptor {
    let weapon = json!({
        "damage": 30, "range": 2.2, "resolution": "melee", "viewmodel": viewmodel,
        "primary": primary,
    });
    let mut descriptor = mesh_descriptor(name, false);
    descriptor.mesh = None;
    let weapon: WeaponDescriptor = serde_json::from_value(weapon).unwrap();
    descriptor.weapon = Some(weapon.validate().unwrap());
    descriptor
}

fn blade(steps: Vec<Value>) -> EntityTypeDescriptor {
    weapon("blade", Some(VIEW), action(steps))
}

fn declaring(types: Vec<EntityTypeDescriptor>) -> ScriptCtx {
    let ctx = ScriptCtx::new();
    declare(&ctx, types);
    ctx
}

fn declare(ctx: &ScriptCtx, types: Vec<EntityTypeDescriptor>) {
    ctx.data_registry.borrow_mut().replace_entity_types(types);
}

fn rows(ctx: &ScriptCtx) -> Vec<StrikeTimingRow> {
    ctx.registry.borrow().strike_timings().rows().to_vec()
}

/// A row's length, window, clip and source.
type Read = (u32, (u32, u32), Option<String>, &'static str);

fn read(ctx: &ScriptCtx) -> Vec<Read> {
    rows(ctx)
        .iter()
        .map(|row| {
            let timing = row.timing;
            let clip = row.clip.as_deref().map(str::to_owned);
            (timing.swing_ms, timing.window_ms, clip, row.source.as_str())
        })
        .collect()
}

fn warnings(capture: &LogCapture) -> Vec<String> {
    let records = capture.records().into_iter();
    let warned = records.filter(|record| record.level <= Level::Warn);
    warned
        .map(|record| record.message)
        .filter(|message| message.starts_with("[Strikes]"))
        .collect()
}

#[test]
fn a_strike_reads_its_clips_span_then_its_numbers_then_its_clips_length() {
    let numbers = || json!({ "swingMs": 350, "window": { "startMs": 90, "endMs": 170 } });
    let window = || json!({ "window": { "startMs": 90, "endMs": 170 } });
    for (clip, fields, expected) in [
        // Rounded once, to the nearest millisecond.
        ("slash", json!({}), (400, (120, 201), "clip")),
        ("slash", numbers(), (400, (120, 201), "clip")),
        ("point", numbers(), (350, (90, 170), "ms_clip_lacks_hit")),
        ("bare", numbers(), (350, (90, 170), "ms_clip_lacks_hit")),
        ("bare", window(), (170, (90, 170), "ms_clip_lacks_hit")),
        (
            "bare",
            json!({ "swingMs": 350 }),
            (350, (0, 0), "ms_clip_lacks_hit"),
        ),
        ("bare", json!({}), (700, (0, 0), "ms_clip_lacks_hit")),
        ("point", json!({}), (500, (0, 0), "ms_clip_lacks_hit")),
        ("nowhere", numbers(), (350, (90, 170), "ms_clip_missing")),
        ("nowhere", json!({}), (0, (0, 0), "ms_clip_missing")),
    ] {
        let label = format!("{clip} {fields}");
        let ctx = declaring(vec![blade(vec![strike(clip, fields)])]);
        install_strike_timings(&ctx, Some(&models()));
        let (length, window, source) = expected;
        let expected = (length, window, Some(clip.to_string()), source);
        assert_eq!(read(&ctx), [expected], "{label}");
    }
}

#[test]
fn a_strike_with_no_clip_or_no_view_to_play_one_runs_on_its_numbers_in_silence() {
    let capture = LogCapture::start();
    let numbers = json!({ "swingMs": 350, "window": { "startMs": 90, "endMs": 170 } });
    let mut unnamed = strike("slash", numbers.clone());
    unnamed.as_object_mut().unwrap().remove("view");
    let ctx = declaring(vec![
        blade(vec![unnamed]),
        weapon("knife", None, action(vec![strike("slash", numbers)])),
    ]);
    install_strike_timings(&ctx, Some(&models()));
    let authored = (350, (90, 170), None, "ms");
    assert_eq!(read(&ctx), [authored.clone(), authored]);
    assert!(warnings(&capture).is_empty());
}

#[test]
fn a_viewmodel_that_cannot_play_its_clips_times_nothing() {
    // One with no skin, and one that did not load.
    let mut rigid = HitZoneStore::new();
    add_model(
        &mut rigid,
        VIEW,
        0,
        &[("slash", 0.4, Some((0.1, Some(0.2))))],
    );
    for models in [rigid, HitZoneStore::new()] {
        let ctx = declaring(vec![blade(vec![strike(
            "slash",
            json!({ "swingMs": 350 }),
        )])]);
        install_strike_timings(&ctx, Some(&models));
        let expected = (350, (0, 0), Some("slash".to_string()), "ms_clip_missing");
        assert_eq!(read(&ctx), [expected]);
    }
}

#[test]
fn a_level_without_the_clips_forgets_the_last_ones() {
    let capture = LogCapture::start();
    let ctx = declaring(vec![blade(vec![strike(
        "slash",
        json!({ "swingMs": 350 }),
    )])]);
    let expected = |length, window, source| (length, window, Some("slash".to_string()), source);
    install_strike_timings(&ctx, None);
    let unresolved = expected(350, (0, 0), "ms_clip_missing");
    assert_eq!(
        read(&ctx),
        std::slice::from_ref(&unresolved),
        "at mod commit"
    );
    install_strike_timings(&ctx, Some(&models()));
    assert_eq!(read(&ctx), [expected(400, (120, 201), "clip")], "a level");
    install_strike_timings(&ctx, None);
    assert_eq!(read(&ctx), [unresolved], "unloaded");
    assert!(
        warnings(&capture).is_empty(),
        "with no level, none is judged"
    );
}

// ---------------------------------------------------------------------------
// Warnings
// ---------------------------------------------------------------------------

const CHAIN: [u32; 2] = [300, 600];

/// A combo whose first strike plays `clip` ahead of a chain from 300 ms to 600.
fn combo(clip: &str) -> Value {
    let chain = json!({ "chain": { "startMs": CHAIN[0], "endMs": CHAIN[1] } });
    action(vec![strike(clip, chain), strike("slash", json!({}))])
}

#[test]
fn a_clip_that_times_a_strike_badly_warns_with_everything_that_names_it() {
    for (clip, says) in [
        ("slash", None),
        ("nowhere", Some("no viewmodel with such a clip")),
        ("bare", Some("no `hit` span")),
        ("point", Some("no `hit` span")),
        ("late", Some("after the chain opens at 300 ms")),
        ("later", Some("after the chain closes at 600 ms")),
    ] {
        let capture = LogCapture::start();
        let mut blade = weapon("blade", Some(VIEW), combo("slash"));
        let low = json!({ "name": "low", "secondary": combo(clip) });
        let weapon = blade.weapon.as_mut().unwrap();
        weapon.modes = vec![serde_json::from_value(low).unwrap()];
        install_strike_timings(&declaring(vec![blade]), Some(&models()));
        let warned = warnings(&capture);
        let Some(says) = says else {
            assert!(warned.is_empty(), "{clip}: {warned:?}");
            continue;
        };
        let [warned] = &warned[..] else {
            panic!("{clip}: {warned:?}");
        };
        let clip = format!("clip `{clip}`");
        for part in [
            "`blade`",
            "mode `low`",
            "secondary",
            "strike 0",
            &clip,
            says,
        ] {
            assert!(warned.contains(part), "{part} in {warned}");
        }
    }
}

#[test]
fn a_late_span_on_an_actions_last_strike_is_no_problem() {
    let capture = LogCapture::start();
    let chain = json!({ "chain": { "startMs": 300, "endMs": 600 } });
    let ctx = declaring(vec![blade(vec![strike("later", chain)])]);
    install_strike_timings(&ctx, Some(&models()));
    assert!(warnings(&capture).is_empty(), "nothing follows it");
}

#[test]
fn a_problem_warns_once_a_level_and_a_new_one_warns_through_a_reload() {
    let capture = LogCapture::start();
    let mut models = models();
    let with = |clip| vec![weapon("blade", Some(VIEW), combo(clip))];
    let ctx = declaring(with("late"));
    install_strike_timings(&ctx, Some(&models));
    install_strike_timings(&ctx, Some(&models));
    assert_eq!(warnings(&capture).len(), 1, "a reload that leaves it alone");
    declare(&ctx, with("nowhere"));
    install_strike_timings(&ctx, Some(&models));
    assert_eq!(warnings(&capture).len(), 2, "a reload that makes another");

    let clips = [("slash", 0.4, Some((0.1, Some(0.2))))];
    models.clear();
    add_model(&mut models, VIEW, 1, &clips);
    install_strike_timings(&ctx, Some(&models));
    assert_eq!(warnings(&capture).len(), 3, "the next level");
}

// ---------------------------------------------------------------------------
// Attacks
// ---------------------------------------------------------------------------

/// A graph whose `claw` attack swings `strike`, its action firing it with the
/// fields of `at`.
fn clawing(strike: Value, at: &Value) -> postretro_foundation::BehaviorGraphDescriptor {
    let mut action = json!({ "attack": "claw" });
    let at = at.as_object().unwrap().clone();
    action.as_object_mut().unwrap().extend(at);
    serde_json::from_value(json!({
        "initial": "idle", "moveSpeed": 3.0,
        "attacks": { "claw": { "cooldownMs": 900, "strike": strike } },
        "activities": {
            "idle": { "animation": "idle", "motion": "hold" },
            "claw_release": {
                "animation": "attack", "motion": "hold", "attackTurn": "claw",
                "action": action,
            },
        },
        "transitions": {},
    }))
    .unwrap()
}

#[test]
fn an_attacks_row_is_timed_by_its_release_clips_span_or_its_numbers_and_never_warns() {
    let capture = LogCapture::start();
    let numbers = json!({
        "name": "rake", "arc": 90, "reach": 2, "damage": 8,
        "window": { "startMs": 0, "endMs": 90 },
    });
    let at_hit = json!({ "at": "hit" });
    // A span of 150 ms at twice its rate, a point, a missing clip, no event.
    let span = Some((0.3, Some(0.45)));
    let own = (90, (0, 90), None, "ms");
    for (hit, at, expected) in [
        (
            span,
            at_hit.clone(),
            (75, (0, 75), Some("attack_clip".to_string()), "clip"),
        ),
        (Some((0.3, None)), at_hit.clone(), own.clone()),
        (None, at_hit, own.clone()),
        (span, json!({}), own),
    ] {
        let mut models = HitZoneStore::new();
        add_model(&mut models, "decraniated", 1, &[("attack_clip", 1.0, hit)]);
        let mut brute = behavior_enemy_descriptor("brute");
        brute.behavior = Some(clawing(numbers.clone(), &at).into());
        let mesh = brute.mesh.as_mut().unwrap();
        mesh.animations.get_mut("attack").unwrap().playback_rate = Some(2.0);
        let ctx = declaring(vec![brute]);
        install_strike_timings(&ctx, Some(&models));
        assert_eq!(&*rows(&ctx)[0].owner, "brute:claw");
        assert_eq!(read(&ctx), [expected], "{hit:?} {at}");
    }
    assert!(warnings(&capture).is_empty());
}

// A row for each event its clip has, in the clip's order: a span its own window,
// a point the strike's.
#[test]
fn an_attack_of_several_moments_has_a_row_for_each() {
    let numbers = json!({
        "name": "rake", "arc": 90, "reach": 2, "damage": 8,
        "window": { "startMs": 0, "endMs": 90 },
    });
    let events = vec![
        ("last", 0.6, Some(0.65)),
        ("first", 0.2, Some(0.24)),
        ("point", 0.4, None),
    ];
    let mut models = HitZoneStore::new();
    let clips = [("attack_clip", 1.0, events)];
    add_marked_model(&mut models, "decraniated", 1, &clips);
    let mut brute = behavior_enemy_descriptor("brute");
    let at = json!({ "at": ["last", "gone", "point", "first"] });
    brute.behavior = Some(clawing(numbers, &at).into());
    let ctx = declaring(vec![brute]);
    install_strike_timings(&ctx, Some(&models));
    let clip = || Some("attack_clip".to_string());
    assert_eq!(
        read(&ctx),
        [
            (40, (0, 40), clip(), "clip"),
            (90, (0, 90), None, "ms"),
            (50, (0, 50), clip(), "clip"),
        ]
    );
    let rows = rows(&ctx);
    assert!(rows.iter().all(|row| &*row.owner == "brute:claw"));
    let steps: Vec<_> = rows.iter().map(|row| row.step).collect();
    assert_eq!(steps, [0, 1, 2]);
}

/// A brute clawing with `window` at every event of its one-second clip, played
/// at twice its rate, `passes` times over.
fn raking(window: Value, events: Vec<Mark<'static>>, passes: u32) -> (ScriptCtx, HitZoneStore) {
    let at: Vec<_> = events.iter().map(|&(name, ..)| name).collect();
    let at = json!({ "at": at });
    let mut models = HitZoneStore::new();
    let clips = [("attack_clip", 1.0, events)];
    add_marked_model(&mut models, "decraniated", 1, &clips);
    let mut brute = behavior_enemy_descriptor("brute");
    let numbers = json!({
        "name": "rake", "arc": 90, "reach": 2, "damage": 8, "window": window,
    });
    let mut graph = clawing(numbers, &at);
    let release = graph.envelope.activities.get_mut("claw_release").unwrap();
    release.passes = (passes > 1).then_some(passes);
    brute.behavior = Some(graph.into());
    let mesh = brute.mesh.as_mut().unwrap();
    mesh.animations.get_mut("attack").unwrap().playback_rate = Some(2.0);
    (declaring(vec![brute]), models)
}

fn opening_at(start_ms: u32) -> Value {
    json!({ "startMs": start_ms, "endMs": 120 })
}

#[test]
fn a_later_moment_ends_the_window_of_the_one_before() {
    let events = vec![("a", 0.1, Some(0.5)), ("b", 0.3, None), ("c", 0.4, None)];
    let clip = || Some("attack_clip".to_string());
    // Moments 100 ms and then 50 ms apart as it plays. The rows of a repeating
    // release are its last pass's.
    for passes in [1, 2] {
        let (ctx, models) = raking(opening_at(40), events.clone(), passes);
        install_strike_timings(&ctx, Some(&models));
        assert_eq!(
            read(&ctx),
            [
                (100, (0, 100), clip(), "clip"),
                (50, (40, 50), None, "ms"),
                (120, (40, 120), None, "ms"),
            ],
        );
    }
}

// The same brute, clawing with its own strike or with a blade it carries.
#[test]
fn a_moment_whose_window_opens_after_the_next_warns_once() {
    let never = Some("`b` never hits");
    let last_pass = Some("`b` hits only on the last pass");
    // Clip seconds at twice the rate, so a tick is a thirtieth of one.
    let at = |b: f32, c: f32| vec![("a", 0.0, Some(0.01)), ("b", b, None), ("c", c, None)];
    let two = |b: f32| vec![("a", 0.1, Some(0.11)), ("b", b, None)];
    for (label, events, passes, opens, warns) in [
        ("50 ms, on ticks 3 and 3", at(0.3, 0.4), 1, 50, never),
        ("on ticks 3 and 2", at(0.3, 0.4), 1, 49, None),
        ("40 ms is up to 3 ticks, and 2", at(0.3, 0.38), 1, 40, None),
        (
            "both on one tick, which it opens on",
            at(0.3, 0.3),
            1,
            10,
            None,
        ),
        (
            "both on one tick, opening on the next",
            at(0.3, 0.3),
            1,
            20,
            never,
        ),
        ("a pass ends 100 ms after", two(0.9), 1, 100, None),
        (
            "the next pass's first, 100 ms on",
            two(0.9),
            2,
            100,
            last_pass,
        ),
        (
            "the next pass's first, with a tick left",
            two(0.9),
            2,
            90,
            None,
        ),
    ] {
        let rake = || raking(opening_at(opens), events.clone(), passes);
        let (ctx, _) = rake();
        let mut carrying = ctx.data_registry.borrow().entities.clone();
        let graph = std::sync::Arc::make_mut(carrying[0].behavior.as_mut().unwrap());
        let claw = graph.attacks.get_mut("claw").unwrap();
        (claw.strike, claw.weapon) = (None, Some("blade".to_string()));
        let mut unnamed = strike("slash", json!({ "window": opening_at(opens) }));
        unnamed.as_object_mut().unwrap().remove("view");
        carrying.push(blade(vec![unnamed]));
        let mut charging = carrying.clone();
        let charge = json!({ "minMs": 0, "fullMs": 200 });
        let primary = &mut charging[1].weapon.as_mut().unwrap().primary;
        primary.charge = Some(serde_json::from_value(charge).unwrap());
        for (swings, ctx, warns) in [
            ("its own", ctx, warns),
            ("a blade", declaring(carrying), warns),
            ("a charged blade", declaring(charging), None),
        ] {
            let capture = LogCapture::start();
            let (_, models) = rake();
            // The second is a reload.
            for _ in 0..2 {
                install_strike_timings(&ctx, Some(&models));
            }
            let warned = warnings(&capture);
            let expected = usize::from(warns.is_some());
            assert_eq!(warned.len(), expected, "{label}, {swings}: {warned:?}");
            for (warning, says) in warned.iter().zip(warns) {
                let named = warning.contains("`brute:claw`") && warning.contains(says);
                assert!(named, "{label}, {swings}: {warning}");
            }
        }
    }
}
