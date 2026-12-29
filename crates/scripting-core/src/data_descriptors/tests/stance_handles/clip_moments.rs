// `at` as a list of clip events, on a release and on an activity's own action,
// through both runtimes.
// See: context/lib/scripting.md §2 (Attack and stance declarations)

use postretro_foundation::{ActionVerb, ClipMoments};

use super::*;

/// The brute's release firing `at`, written in each language.
fn releasing(js_at: &str, lua_at: &str) -> (EntityTypeDescriptor, EntityTypeDescriptor) {
    let (js, lua) = (js_release(js_at, ""), lua_release(lua_at, ""));
    (
        js_loaded(&Brute {
            slam: &js,
            ..JS_BRUTE
        }),
        lua_loaded(&Brute {
            slam: &lua,
            ..LUA_BRUTE
        }),
    )
}

fn js_release(at: &str, more: &str) -> String {
    format!(
        r#", release: {{ animation: "smash_strike", at: {at}{more} }}, recover: {{ animation: "idle" }}"#
    )
}

fn lua_release(at: &str, more: &str) -> String {
    format!(
        r#", release = {{ animation = "smash_strike", at = {at}{more} }}, recover = {{ animation = "idle" }}"#
    )
}

fn at_of(entity: &EntityTypeDescriptor, activity: &str) -> (Option<ClipMoments>, bool) {
    let graph = entity.behavior.as_ref().expect("behavior");
    match graph.envelope.activities[activity].action.clone() {
        Some(ActionVerb::Attack { at, at_default, .. }) => (at, at_default),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_release_lists_its_clip_events_in_both_runtimes() {
    let (js, lua) = releasing(
        r#"["hit", "hit_2", "hit_3"]"#,
        r#"{ "hit", "hit_2", "hit_3" }"#,
    );
    assert_eq!(js.behavior, lua.behavior);
    let listed = ClipMoments::from(["hit", "hit_2", "hit_3"]);
    assert_eq!(at_of(&js, "slam_release"), (Some(listed), false));
    // What stood before a list could.
    for (js_at, lua_at, expected) in [
        (r#""hit""#, r#""hit""#, (Some("hit".into()), false)),
        ("undefined", "nil", (Some("hit".into()), true)),
        ("false", "false", (None, false)),
    ] {
        let (js, lua) = releasing(js_at, lua_at);
        assert_eq!(js.behavior, lua.behavior, "{js_at}");
        assert_eq!(at_of(&js, "slam_release"), expected, "{js_at}");
    }
}

#[test]
fn a_malformed_release_list_rejects_with_its_path_in_both_runtimes() {
    let more = [(r#", motion: "leap""#, r#", motion = "leap""#), ("", "")];
    for (js_at, lua_at, (js_more, lua_more), needles) in [
        ("[]", "{}", more[1], [".release.at`", "no clip event"]),
        (
            r#"["hit", "hit"]"#,
            r#"{ "hit", "hit" }"#,
            more[1],
            [".release.at[1]`", "again"],
        ),
        (
            r#"["hit", "2hit"]"#,
            r#"{ "hit", "2hit" }"#,
            more[1],
            [".release.at[1]`", "must name a clip event"],
        ),
        (
            r#"["hit", false]"#,
            r#"{ "hit", false }"#,
            more[1],
            [".release.at[1]`", "found `false`"],
        ),
        (
            r#"["hit", "hit_2"]"#,
            r#"{ "hit", "hit_2" }"#,
            more[0],
            [".release.at`", "arrives at one moment"],
        ),
    ] {
        assert_rejects_in_both(
            js_at,
            &Brute {
                slam: &js_release(js_at, js_more),
                ..JS_BRUTE
            },
            &Brute {
                slam: &lua_release(lua_at, lua_more),
                ..LUA_BRUTE
            },
            &needles,
        );
    }
}

fn js_claw(at: &str) -> String {
    format!(
        r#"(() => {{
            const claw = {{ kind: "attack", name: "claw", strike: {{ kind: "strike", name: "strike", arc: 90, reach: 2, damage: 2 }}, cooldownMs: 500 }};
            return {{ canonicalName: "hunter", components: {{ behavior: {{
                initial: "claw", moveSpeed: 3, transitions: {{}},
                activities: {{ claw: {{ animation: "attack_claw", action: {{ attack: claw, at: {at} }} }} }}
            }} }} }};
        }})()"#
    )
}

fn lua_claw(at: &str) -> String {
    format!(
        r#"local claw = {{ kind = "attack", name = "claw", strike = {{ kind = "strike", name = "strike", arc = 90, reach = 2, damage = 2 }}, cooldownMs = 500 }}
        return {{ canonicalName = "hunter", components = {{ behavior = {{
            initial = "claw", moveSpeed = 3, transitions = {{}},
            activities = {{ claw = {{ animation = "attack_claw", action = {{ attack = claw, at = {at} }} }} }}
        }} }} }}"#
    )
}

#[test]
fn an_actions_list_loads_and_rejects_with_its_path_in_both_runtimes() {
    let js = eval_js(&js_claw(r#"["cross", "cross_2"]"#), |ctx, value| {
        entity_descriptor_from_js(ctx, value).expect("the TypeScript claw loads")
    });
    let lua = eval_lua(&lua_claw(r#"{ "cross", "cross_2" }"#), |value| {
        entity_descriptor_from_lua(value).expect("the Luau claw loads")
    });
    assert_eq!(js.behavior, lua.behavior);
    let listed = ClipMoments::from(["cross", "cross_2"]);
    assert_eq!(at_of(&js, "claw"), (Some(listed), false));

    for (js_at, lua_at, path) in [
        ("[]", "{}", "activities.claw.action.at`"),
        ("false", "false", "activities.claw.action.at`"),
        (
            r#"["a", "a"]"#,
            r#"{ "a", "a" }"#,
            "activities.claw.action.at[1]`",
        ),
        (
            r#"["a", "a-b"]"#,
            r#"{ "a", "a-b" }"#,
            "activities.claw.action.at[1]`",
        ),
        (
            r#"["a", false]"#,
            r#"{ "a", false }"#,
            "activities.claw.action.at[1]`",
        ),
    ] {
        let js = eval_js(&js_claw(js_at), |ctx, value| {
            entity_descriptor_from_js(ctx, value)
                .unwrap_err()
                .to_string()
        });
        let lua = eval_lua(&lua_claw(lua_at), |value| {
            entity_descriptor_from_lua(value).unwrap_err().to_string()
        });
        for error in [js, lua] {
            assert!(error.contains(path), "{js_at}: {error}");
        }
    }
}
