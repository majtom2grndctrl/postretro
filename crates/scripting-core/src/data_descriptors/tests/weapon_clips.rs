// Tests: a weapon's `clips` and a player's `arms`. Every case runs in QuickJS
// and Luau, and the two must agree on the descriptor or on the message.

use std::collections::BTreeMap;

use super::super::*;
use super::common::*;

const JS_WEAPON: &str = r#"damage: 12, range: 64, resolution: "hitscan", primary: { trigger: "press", recoveryMs: 180, steps: [{ kind: "shot" }] }"#;
const LUA_WEAPON: &str = r#"damage = 12, range = 64, resolution = "hitscan", primary = { trigger = "press", recoveryMs = 180, steps = { { kind = "shot" } } }"#;
const VIEWMODEL: &str = r#"viewmodel: "models/rifle/view.gltf", "#;
const MOVEMENT: &str = "movement: { \
    capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 }, \
    ground: { speed: { walk: 7.0, run: 11.0, crouch: 3.0 }, accel: 10.0, stepHeight: 0.3, maxSlope: 45.0 }, \
    air: { forwardSteer: 0.0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0.0 }, \
    fall: { terminalVelocity: 40.0 } }";

type Parsed = Result<EntityTypeDescriptor, DescriptorError>;

/// The Luau spelling of a JS literal that uses only plain keys, numbers,
/// strings, booleans, `null` and `[]`.
fn to_lua(js: &str) -> String {
    js.replace(": ", " = ")
        .replace("null", "nil")
        .replace("[]", "{}")
        .replace("Infinity", "math.huge")
        .replace("NaN", "(0/0)")
}

fn entity_pair(name: &str, js: &str, lua: &str) -> [Parsed; 2] {
    [
        eval_js(
            &format!("({{ canonicalName: '{name}', components: {js} }})"),
            entity_descriptor_from_js,
        ),
        eval_lua(
            &format!("return {{ canonicalName = '{name}', components = {lua} }}"),
            entity_descriptor_from_lua,
        ),
    ]
}

/// A weapon with `fields` ahead of `clips`.
fn weapon_pair(fields: &str, js: &str, lua: &str) -> [Parsed; 2] {
    let lua_fields = to_lua(fields);
    entity_pair(
        "rifle",
        &format!("{{ weapon: {{ {JS_WEAPON}, {fields}clips: {js} }} }}"),
        &format!("{{ weapon = {{ {LUA_WEAPON}, {lua_fields}clips = {lua} }} }}"),
    )
}

fn arms_pair(js: &str, lua: &str) -> [Parsed; 2] {
    let lua_movement = to_lua(MOVEMENT);
    entity_pair(
        "player",
        &format!("{{ {MOVEMENT}, arms: {js} }}"),
        &format!("{{ {lua_movement}, arms = {lua} }}"),
    )
}

#[track_caller]
fn same_descriptor(case: &str, [js, lua]: [Parsed; 2]) -> EntityTypeDescriptor {
    let js = js.unwrap_or_else(|error| panic!("JS rejected {case}: {error}"));
    let lua = lua.unwrap_or_else(|error| panic!("Luau rejected {case}: {error}"));
    assert_eq!(js, lua, "JS and Luau parse {case} differently");
    js
}

#[track_caller]
fn same_clips(js: &str) -> Option<WeaponClips> {
    let parsed = weapon_pair(VIEWMODEL, js, &to_lua(js));
    same_descriptor(js, parsed).weapon.unwrap().clips
}

#[track_caller]
fn same_arms(js: &str) -> Option<ArmsDescriptor> {
    same_descriptor(js, arms_pair(js, &to_lua(js))).arms
}

/// Both parsers reject with exactly `reason`, after the descriptor's name.
#[track_caller]
fn assert_rejects(case: &str, name: &str, parsed: [Parsed; 2], reason: &str) {
    let expected = DescriptorError::InvalidShape {
        reason: format!("descriptor `{name}`: {reason}"),
    }
    .to_string();
    for (runtime, out) in ["JS", "Luau"].into_iter().zip(parsed) {
        let Err(error) = out else {
            panic!("{runtime} must reject {case}");
        };
        assert_eq!(error.to_string(), expected, "{runtime} {case}");
    }
}

#[track_caller]
fn assert_clips_rejected(js: &str, reason: &str) {
    assert_rejects(js, "rifle", weapon_pair(VIEWMODEL, js, &to_lua(js)), reason);
}

fn view(clip: &str) -> ViewClipEntry {
    ViewClipEntry {
        clip: clip.to_string(),
        crossfade_ms: None,
        events: Default::default(),
    }
}

fn body(state: &str) -> BodyClipEntry {
    BodyClipEntry {
        state: state.to_string(),
        events: Default::default(),
    }
}

#[test]
fn clips_and_arms_parsers_accept_and_refuse_alike() {
    // Each action alone, in each view.
    for action in WeaponClipAction::ALL {
        let key = action.key();
        let clips = same_clips(&format!("{{ view: {{ {key}: {{ clip: 'a' }} }} }}")).unwrap();
        for other in WeaponClipAction::ALL {
            let expected = (other == action).then(|| view("a"));
            assert_eq!(clips.view.get(other), expected.as_ref(), "{key} {other:?}");
            assert_eq!(clips.body.get(other), None, "{key} {other:?}");
        }
        let clips = same_clips(&format!("{{ body: {{ {key}: {{ state: 's' }} }} }}")).unwrap();
        for other in WeaponClipAction::ALL {
            let expected = (other == action).then(|| body("s"));
            assert_eq!(clips.body.get(other), expected.as_ref(), "{key} {other:?}");
            assert_eq!(clips.view.get(other), None, "{key} {other:?}");
        }
    }

    // Every field of an entry, and an event with each half alone.
    let longest = "é".repeat(MAX_DESCRIPTOR_CUE_NAME_BYTES / 2);
    let clips = same_clips(&format!(
        "{{ view: {{ reload: {{ clip: 'reload', crossfadeMs: 40.5, events: {{ \
             both: {{ sound: 'weapons/in', emits: 'magSeated' }}, \
             heard: {{ sound: 'weapons/out' }}, \
             told: {{ emits: '{longest}' }} }} }} }}, \
           body: {{ reload: {{ state: 'rifle_reload', events: {{ swap: {{ sound: 'weapons/in' }} }} }} }} }}"
    ))
    .unwrap();
    let reload = clips.view.get(WeaponClipAction::Reload).unwrap();
    assert_eq!(reload.crossfade_ms, Some(40.5));
    let event = |sound: Option<&str>, emits: Option<&str>| ViewClipEvent {
        sound: sound.map(str::to_string),
        emits: emits.map(str::to_string),
    };
    assert_eq!(
        reload.events,
        BTreeMap::from([
            (
                "both".to_string(),
                event(Some("weapons/in"), Some("magSeated"))
            ),
            ("heard".to_string(), event(Some("weapons/out"), None)),
            ("told".to_string(), event(None, Some(longest.as_str()))),
        ])
    );
    assert_eq!(
        clips.body.get(WeaponClipAction::Reload).unwrap().events,
        BTreeMap::from([(
            "swap".to_string(),
            BodyClipEvent {
                sound: "weapons/in".to_string(),
            }
        )])
    );
    let cut = same_clips("{ view: { fire: { clip: 'fire', crossfadeMs: 0 } } }").unwrap();
    assert_eq!(cut.view.fire.unwrap().crossfade_ms, Some(0.0));

    // Null and Luau nil read as omitted at every level.
    assert_eq!(same_clips("null"), None);
    assert_eq!(same_clips("{}"), Some(WeaponClips::default()));
    assert_eq!(
        same_clips("{ view: null, body: { idle: null } }"),
        Some(WeaponClips::default())
    );
    assert_eq!(
        same_clips(
            "{ view: { idle: { clip: 'idle', crossfadeMs: null, events: null }, \
             draw: { clip: 'draw', events: { gone: null } } } }"
        )
        .unwrap()
        .view,
        WeaponClipSet {
            idle: Some(view("idle")),
            draw: Some(view("draw")),
            ..Default::default()
        }
    );
    // An empty JS array holds what an empty Luau table does, at every level.
    for js in ["[]", "{ view: [], body: [] }"] {
        assert_eq!(same_clips(js), Some(WeaponClips::default()), "{js}");
    }
    let silent = same_clips(
        "{ view: { idle: { clip: 'a', events: [] } }, body: { idle: { state: 's', events: [] } } }",
    )
    .unwrap();
    assert_eq!(silent.view.idle, Some(view("a")));
    assert_eq!(silent.body.idle, Some(body("s")));
    // Body clips play on the wielder, so they need no viewmodel.
    let bare = "{ body: { fire: { state: 'rifle_fire' } } }";
    let bare = same_descriptor(bare, weapon_pair("", bare, &to_lua(bare)));
    assert_eq!(
        bare.weapon.unwrap().clips.unwrap().body.fire,
        Some(body("rifle_fire"))
    );

    // Arms, with and without a placement.
    let placement = WeaponPlacementDescriptor {
        offset: PlacementOffset {
            right: 0.5,
            up: -0.25,
            forward: 1.0,
        },
        rotation: PlacementRotation {
            yaw: 1.0,
            pitch: 2.0,
            roll: 3.0,
        },
    };
    for (js, placement) in [
        (
            "{ model: 'models/arms.gltf', placement: { positionFromCenter: { right: 0.5, up: -0.25, forward: 1 }, \
             rotation: { yaw: 1, pitch: 2, roll: 3 } } }",
            placement,
        ),
        ("{ model: 'models/arms.gltf' }", Default::default()),
        (
            "{ model: 'models/arms.gltf', placement: null }",
            Default::default(),
        ),
        (
            "{ model: 'models/arms.gltf', placement: { positionFromCenter: {}, rotation: null } }",
            Default::default(),
        ),
        (
            "{ model: 'models/arms.gltf', placement: [] }",
            Default::default(),
        ),
    ] {
        let expected = ArmsDescriptor {
            model: "models/arms.gltf".to_string(),
            placement,
        };
        assert_eq!(same_arms(js), Some(expected), "{js}");
    }
    assert_eq!(same_arms("null"), None);

    // A value of the wrong type, spelled apart because the runtimes differ.
    for (js, lua, reason) in [
        (
            "false",
            "false",
            "`components.weapon.clips` must be an object",
        ),
        (
            "[1]",
            "{ 1 }",
            "`components.weapon.clips` must be an object",
        ),
        (
            "() => ({})",
            "function() end",
            "`components.weapon.clips` must be an object",
        ),
        (
            "{ view: { fire: 'fire' } }",
            "{ view = { fire = 'fire' } }",
            "`components.weapon.clips.view.fire` must be an object",
        ),
        (
            "{ view: { fire: { clip: 'fire', events: [{ sound: 'a' }] } } }",
            "{ view = { fire = { clip = 'fire', events = { { sound = 'a' } } } } }",
            "`components.weapon.clips.view.fire.events` must be an object",
        ),
        (
            "{ body: { fire: { state: 's', events: { hit: 'a' } } } }",
            "{ body = { fire = { state = 's', events = { hit = 'a' } } } }",
            "`components.weapon.clips.body.fire.events.hit` must be an object",
        ),
        (
            "{ body: { fire: { state: 's', events: { ' ': { sound: 'a' } } } } }",
            "{ body = { fire = { state = 's', events = { [' '] = { sound = 'a' } } } } }",
            "`components.weapon.clips.body.fire.events` holds an event with no name",
        ),
        // Inherited keys are named rather than read.
        (
            "Object.create({ view: {} })",
            "setmetatable({}, { __index = { view = {} } })",
            "`components.weapon.clips.view` is inherited; author it directly on `components.weapon.clips`",
        ),
        (
            "{ body: { fire: { state: 's', events: Object.create({ hit: { sound: 'a' } }) } } }",
            "{ body = { fire = { state = 's', events = setmetatable({}, { __index = { hit = { sound = 'a' } } }) } } }",
            "`components.weapon.clips.body.fire.events.hit` is inherited; author it directly on `components.weapon.clips.body.fire.events`",
        ),
    ] {
        assert_rejects(js, "rifle", weapon_pair(VIEWMODEL, js, lua), reason);
    }
    assert_rejects(
        "inherited clips",
        "rifle",
        entity_pair(
            "rifle",
            &format!(
                "{{ weapon: Object.assign(Object.create({{ clips: {{}} }}), {{ {JS_WEAPON} }}) }}"
            ),
            &format!(
                "{{ weapon = setmetatable({{ {LUA_WEAPON} }}, {{ __index = {{ clips = {{}} }} }}) }}"
            ),
        ),
        "`components.weapon.clips` is inherited; author it directly on `components.weapon`",
    );
    assert_rejects(
        "inherited arms",
        "player",
        entity_pair(
            "player",
            &format!(
                "Object.assign(Object.create({{ arms: {{ model: 'a.gltf' }} }}), {{ {MOVEMENT} }})"
            ),
            &format!(
                "setmetatable({{ {} }}, {{ __index = {{ arms = {{ model = 'a.gltf' }} }} }})",
                to_lua(MOVEMENT)
            ),
        ),
        "`components.arms` is inherited; author it directly on `components`",
    );
}

#[test]
fn clips_refusals_name_descriptor_and_key_path() {
    let past_longest = "é".repeat(MAX_DESCRIPTOR_CUE_NAME_BYTES / 2 + 1);
    let past_longest_emits = format!(
        "{{ view: {{ reload: {{ clip: 'r', events: {{ e: {{ emits: '{past_longest}' }} }} }} }} }}"
    );
    let bad_sound = |path: &str| {
        format!(
            "`components.weapon.clips.{path}.sound` must be a non-empty sound key of at most 256 UTF-8 bytes using forward slashes with no parent traversal, got `../a`"
        )
    };
    let bad_view_sound = bad_sound("view.reload.events.e");
    let bad_body_sound = bad_sound("body.reload.events.e");
    for (js, reason) in [
        (
            "{ veiw: {} }",
            "`components.weapon.clips.veiw` is not a clips view; expected view or body",
        ),
        (
            "{ view: { holster: { clip: 'a' } } }",
            "`components.weapon.clips.view.holster` is not a weapon action; expected idle, fire, reload, draw or putAway",
        ),
        (
            "{ body: { put_away: { state: 'a' } } }",
            "`components.weapon.clips.body.put_away` is not a weapon action; expected idle, fire, reload, draw or putAway",
        ),
        (
            "{ view: { fire: { clip: 'fire', state: 'a' } } }",
            "`components.weapon.clips.view.fire.state` is not a view clip field; expected clip, crossfadeMs or events",
        ),
        (
            "{ body: { fire: { state: 'fire', crossfadeMs: 40 } } }",
            "`components.weapon.clips.body.fire.crossfadeMs` is not a body clip field; expected state or events",
        ),
        (
            "{ view: { fire: { clip: 'fire', events: { hit: { sond: 'a' } } } } }",
            "`components.weapon.clips.view.fire.events.hit.sond` is not a view event field; expected sound or emits",
        ),
        (
            "{ body: { fire: { state: 'fire', events: { hit: { sound: 'a', emits: 'b' } } } } }",
            "`components.weapon.clips.body.fire.events.hit.emits` is not a body event field; expected sound",
        ),
        (
            "{ view: { fire: { crossfadeMs: 0 } } }",
            "`components.weapon.clips.view.fire.clip` is required",
        ),
        (
            "{ view: { putAway: { clip: ' ' } } }",
            "`components.weapon.clips.view.putAway.clip` must not be empty",
        ),
        (
            "{ view: { draw: { clip: 3 } } }",
            "`components.weapon.clips.view.draw.clip` must be a string",
        ),
        (
            "{ body: { idle: {} } }",
            "`components.weapon.clips.body.idle.state` is required",
        ),
        (
            "{ body: { idle: [] } }",
            "`components.weapon.clips.body.idle.state` is required",
        ),
        (
            "{ body: { idle: { state: '' } } }",
            "`components.weapon.clips.body.idle.state` must not be empty",
        ),
        (
            "{ view: { fire: { clip: 'fire', crossfadeMs: -1 } } }",
            "`components.weapon.clips.view.fire.crossfadeMs` must be finite in [0, 3.4028234663852886e38], got -1",
        ),
        // The bridge refuses a non-finite number too, but not by this path.
        (
            "{ view: { fire: { clip: 'fire', crossfadeMs: NaN } } }",
            "`components.weapon.clips.view.fire.crossfadeMs` must be finite in [0, 3.4028234663852886e38], got NaN",
        ),
        (
            "{ view: { fire: { clip: 'fire', crossfadeMs: '40' } } }",
            "`components.weapon.clips.view.fire.crossfadeMs` must be a number",
        ),
        (
            "{ view: { reload: { clip: 'r', events: { e: {} } } } }",
            "`components.weapon.clips.view.reload.events.e` needs a `sound` or an `emits`",
        ),
        (
            "{ view: { reload: { clip: 'r', events: { e: { sound: 'a', emits: '' } } } } }",
            "`components.weapon.clips.view.reload.events.e.emits` must not be empty",
        ),
        (
            past_longest_emits.as_str(),
            "`components.weapon.clips.view.reload.events.e.emits` must be at most 256 UTF-8 bytes",
        ),
        (
            "{ view: { reload: { clip: 'r', events: { e: { sound: '../a' } } } } }",
            bad_view_sound.as_str(),
        ),
        (
            "{ body: { reload: { state: 'r', events: { e: { sound: '../a' } } } } }",
            bad_body_sound.as_str(),
        ),
        (
            "{ body: { reload: { state: 'r', events: { e: {} } } } }",
            "`components.weapon.clips.body.reload.events.e.sound` is required",
        ),
    ] {
        assert_clips_rejected(js, reason);
    }

    // A view entry's clip lives in the viewmodel, so there must be one.
    for fields in ["", "viewmodel: null, "] {
        let js = "{ view: { idle: { clip: 'idle' } } }";
        assert_rejects(
            js,
            "rifle",
            weapon_pair(fields, js, &to_lua(js)),
            "`components.weapon.clips.view` names clips of the weapon's viewmodel; author `components.weapon.viewmodel` too",
        );
    }

    for (js, reason) in [
        ("3", "`components.arms` must be an object"),
        (
            "{ model: 'a.gltf', plaecment: {} }",
            "`components.arms.plaecment` is not a player arms field; expected model or placement",
        ),
        ("{ placement: {} }", "`components.arms.model` is required"),
        ("[]", "`components.arms.model` is required"),
        ("{ model: '' }", "`components.arms.model` must not be empty"),
        (
            "{ model: '../arms.gltf' }",
            "`components.arms.model` must be a content-relative model path using forward slashes with no parent traversal, got `../arms.gltf`",
        ),
        (
            "{ model: 'a.gltf', placement: { offset: {} } }",
            "`components.arms.placement.offset` is not a placement field; expected positionFromCenter or rotation",
        ),
        (
            "{ model: 'a.gltf', placement: { positionFromCenter: { down: 1 } } }",
            "`components.arms.placement.positionFromCenter.down` is not a position field; expected right, up or forward",
        ),
        (
            "{ model: 'a.gltf', placement: { rotation: { pich: 1 } } }",
            "`components.arms.placement.rotation.pich` is not a rotation field; expected yaw, pitch or roll",
        ),
        (
            "{ model: 'a.gltf', placement: { positionFromCenter: { up: Infinity } } }",
            "`components.arms.placement.positionFromCenter.up` must be finite in [-3.4028234663852886e38, 3.4028234663852886e38], got inf",
        ),
    ] {
        assert_rejects(js, "player", arms_pair(js, &to_lua(js)), reason);
    }
    // Only a player has the first-person view that arms draw in.
    let weapon = format!("weapon: {{ {JS_WEAPON} }}");
    let lua_weapon = format!("weapon = {{ {LUA_WEAPON} }}");
    assert_rejects(
        "arms on a weapon",
        "rifle",
        entity_pair(
            "rifle",
            &format!("{{ {weapon}, arms: {{ model: 'a.gltf' }} }}"),
            &format!("{{ {lua_weapon}, arms = {{ model = 'a.gltf' }} }}"),
        ),
        "`components.arms` belongs on a player, a descriptor with `movement` and no `behavior`",
    );
    // An NPC may carry a `movement` block of its own.
    let npc = r#"behavior: { initial: "idle", activities: { idle: { animation: "idle", motion: "hold" } }, transitions: {}, moveSpeed: 3 }, movement: { spacingRadius: 0.8 }, arms: { model: "a.gltf" }"#;
    assert_rejects(
        "arms on an NPC with a movement block",
        "grunt",
        entity_pair(
            "grunt",
            &format!("{{ {npc} }}"),
            &format!("{{ {} }}", to_lua(npc)),
        ),
        "`components.arms` belongs on a player, a descriptor with `movement` and no `behavior`",
    );
}
