// E16 attack modes through the real SDK in both runtimes: the brief's
// Scripting surface example lowers to the same descriptors from TypeScript and
// Luau, and every authoring rejection names its field path.
// See: context/lib/scripting.md §2 (Attack-mode declarations)

use std::fs;

use postretro_foundation::AttackModeRoute;

use crate::data_descriptors::EntityTypeDescriptor;

use super::tests::temp_mod_root;
use super::*;

fn build(label: &str, files: &[(&str, &str)]) -> StagedManifestBuildResult {
    let dir = temp_mod_root(&format!("attack_modes_{label}"));
    for (file, source) in files {
        fs::write(dir.join(file), source).expect("fixture should be written");
    }
    build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default())
}

fn built(label: &str, files: &[(&str, &str)]) -> Box<transfer::StagedManifest> {
    let result = build(label, files);
    match result.status {
        StagedManifestBuildStatus::Built(manifest) => manifest,
        other => panic!("{label} must build: {other:?} {:?}", result.diagnostics),
    }
}

/// Bundle TypeScript modules through scripts-build (binding-name sugar
/// included) into one `start-script.js`; the first module is the entry.
fn bundle_typescript(label: &str, modules: &[(&str, &str)]) -> String {
    let dir = temp_mod_root(&format!("attack_modes_ts_{label}"));
    for (file, source) in modules {
        fs::write(dir.join(file), source).expect("TypeScript module writes");
    }
    let entry = fs::canonicalize(dir.join(modules[0].0)).expect("entry exists");
    postretro_script_compiler::bundle_entry(&entry).expect("the module bundles")
}

fn built_ts(label: &str, modules: &[(&str, &str)]) -> Box<transfer::StagedManifest> {
    let bundled = bundle_typescript(label, modules);
    built(
        &format!("{label}_ts"),
        &[("start-script.js", bundled.as_str())],
    )
}

fn assert_build_rejects(label: &str, files: &[(&str, &str)], needles: &[&str]) {
    let result = build(label, files);
    assert_eq!(
        result.status,
        StagedManifestBuildStatus::Failed,
        "{label} must fail load"
    );
    assert!(
        result.diagnostics.iter().any(|diagnostic| {
            needles
                .iter()
                .all(|needle| diagnostic.message.contains(needle))
        }),
        "{label}: no diagnostic mentions all of {needles:?}: {:?}",
        result.diagnostics
    );
}

/// A one-module TypeScript mod and its Luau twin each fail load with a
/// diagnostic naming every needle.
fn assert_both_reject(label: &str, ts: &str, luau: &str, needles: &[&str]) {
    let bundled = bundle_typescript(label, &[("start-script.ts", ts)]);
    assert_build_rejects(
        &format!("{label}_ts"),
        &[("start-script.js", bundled.as_str())],
        needles,
    );
    assert_build_rejects(
        &format!("{label}_luau"),
        &[("start-script.luau", luau)],
        needles,
    );
}

fn entity<'a>(entities: &'a [EntityTypeDescriptor], name: &str) -> &'a EntityTypeDescriptor {
    entities
        .iter()
        .find(|entity| entity.canonical_name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no `{name}` descriptor"))
}

fn mode_names(entities: &[EntityTypeDescriptor], weapon: &str) -> Vec<String> {
    entity(entities, weapon)
        .weapon
        .as_ref()
        .expect("a weapon")
        .modes
        .iter()
        .map(|mode| mode.name.clone())
        .collect()
}

// The brief's example, less the command configuration. `modalRifle` lists `burst` too, so one shared mode merges
// across two weapons.
const DAMAGE_TYPES_TS: &str = r#"
import { defineDamageType } from "postretro";
export const shock = defineDamageType({ health: 1 });
export const corrosive = defineDamageType({ health: 1 });
"#;

const SURFACE_TS: &str = r#"
import { activation, attackMode, becomes, defineAttack, defineAttackMode, defineEntity, defineMod, players } from "postretro";
import { corrosive, shock } from "./damage-types";

const shot = activation.shot();
// `wait` is an SDK global (a reaction step), so the alias takes another name.
const pause = activation.wait;
const plasmaBolt = {
  speed: 40, radius: 0.5, lifetimeMs: 5000,
  visual: { body: { kind: "sprite", sprite: "plasma_bolt", size: 1.5 } },
};
const plasmaSplash = { radius: 3 };

export const shockMode = defineAttackMode({ label: "SHOCK", damageType: shock });
export const corrosiveMode = defineAttackMode({ label: "CORROSIVE", damageType: corrosive });

export const elementalRifle = defineEntity({
  canonicalName: "elemental_rifle",
  components: {
    weapon: {
      damage: 10, range: 30, resolution: "hitscan", damageType: shock,
      primary: { trigger: "hold", recoveryMs: 110, steps: [shot] },
      modes: [shockMode, corrosiveMode],
    },
  },
});

export const semi = defineAttackMode({ label: "SEMI" });
export const burst = defineAttackMode({
  label: "BURST",
  primary: { trigger: "press", recoveryMs: 400, steps: [shot, pause(60), shot, pause(60), shot] },
});
export const auto = defineAttackMode({ label: "AUTO", primary: { trigger: "hold", recoveryMs: 90, steps: [shot] } });
export const bolt = defineAttackMode({
  label: "BOLT",
  projectile: plasmaBolt,
  splash: plasmaSplash,
  primary: { trigger: "press", recoveryMs: 500, steps: [shot] },
});
export const longShot = defineAttackMode({ label: "LONG", rangeScale: 1.6, primary: { trigger: "hold", recoveryMs: 750, steps: [shot] } });

export const selectorRifle = defineEntity({
  canonicalName: "selector_rifle",
  components: {
    weapon: {
      damage: 10, range: 30, resolution: "hitscan",
      primary: { trigger: "press", recoveryMs: 120, steps: [shot] },
      secondary: attackMode.cycle(),
      modes: [semi, burst, auto, bolt],
      defaultMode: semi,
      modeSwitchMs: 250,
      sounds: { modeSelect: "weapons/selector_click" },
    },
  },
});

export const modalRifle = defineEntity({
  canonicalName: "modal_rifle",
  components: {
    weapon: {
      damage: 10, range: 12, resolution: "hitscan",
      primary: { trigger: "hold", recoveryMs: 750, steps: [shot] },
      secondary: attackMode.select(longShot),
      modes: [burst, longShot],
    },
  },
});

const spray = defineAttack({ weapon: modalRifle, mode: burst, standoffDistance: 6 });

export const onBurst = players().on(becomes(attackMode.is(burst)), ["burstReady"]);

export default defineMod({
  name: "Acme Elements", id: "acme.elements", version: "1.0.0",
  damageTypes: [shock, corrosive],
  playerEvents: [onBurst],
  entities: [
    elementalRifle, selectorRifle, modalRifle,
    { canonicalName: "rifle_squad", components: { behavior: {
      initial: "fire", moveSpeed: 3,
      activities: { fire: { animation: "walk", motion: "hold", action: { attack: spray } } },
      transitions: {},
    } } },
  ],
});
"#;

const DAMAGE_TYPES_LUAU: &str = r#"
return {
  shock = defineDamageType("shock", { health = 1 }),
  corrosive = defineDamageType("corrosive", { health = 1 }),
}
"#;

const SURFACE_LUAU: &str = r#"
local Postretro = require("postretro")
local DamageTypes = require("./damage-types.luau")
local shock, corrosive = DamageTypes.shock, DamageTypes.corrosive

local shot = Postretro.activation.shot()
local pause = Postretro.activation.wait
local plasmaBolt = {
  speed = 40, radius = 0.5, lifetimeMs = 5000,
  visual = { body = { kind = "sprite", sprite = "plasma_bolt", size = 1.5 } },
}
local plasmaSplash = { radius = 3 }

local shockMode = Postretro.defineAttackMode("shockMode", { label = "SHOCK", damageType = shock })
local corrosiveMode = Postretro.defineAttackMode("corrosiveMode", { label = "CORROSIVE", damageType = corrosive })

local elementalRifle = defineEntity({
  canonicalName = "elemental_rifle",
  components = {
    weapon = {
      damage = 10, range = 30, resolution = "hitscan", damageType = shock,
      primary = { trigger = "hold", recoveryMs = 110, steps = { shot } },
      modes = { shockMode, corrosiveMode },
    },
  },
})

local semi = Postretro.defineAttackMode("semi", { label = "SEMI" })
local burst = Postretro.defineAttackMode("burst", {
  label = "BURST",
  primary = { trigger = "press", recoveryMs = 400, steps = { shot, pause(60), shot, pause(60), shot } },
})
local auto = Postretro.defineAttackMode("auto", { label = "AUTO", primary = { trigger = "hold", recoveryMs = 90, steps = { shot } } })
local bolt = Postretro.defineAttackMode("bolt", {
  label = "BOLT",
  projectile = plasmaBolt,
  splash = plasmaSplash,
  primary = { trigger = "press", recoveryMs = 500, steps = { shot } },
})
local longShot = Postretro.defineAttackMode("longShot", { label = "LONG", rangeScale = 1.6, primary = { trigger = "hold", recoveryMs = 750, steps = { shot } } })

local selectorRifle = defineEntity({
  canonicalName = "selector_rifle",
  components = {
    weapon = {
      damage = 10, range = 30, resolution = "hitscan",
      primary = { trigger = "press", recoveryMs = 120, steps = { shot } },
      secondary = Postretro.attackMode.cycle(),
      modes = { semi, burst, auto, bolt },
      defaultMode = semi,
      modeSwitchMs = 250,
      sounds = { modeSelect = "weapons/selector_click" },
    },
  },
})

local modalRifle = defineEntity({
  canonicalName = "modal_rifle",
  components = {
    weapon = {
      damage = 10, range = 12, resolution = "hitscan",
      primary = { trigger = "hold", recoveryMs = 750, steps = { shot } },
      secondary = attackMode.select(longShot),
      modes = { burst, longShot },
    },
  },
})

local spray = defineAttack("spray", { weapon = modalRifle, mode = burst, standoffDistance = 6 })

local onBurst = Postretro.players():on(Postretro.becomes(Postretro.attackMode.is(burst)), { "burstReady" })

return defineMod({
  name = "Acme Elements", id = "acme.elements", version = "1.0.0",
  damageTypes = { shock, corrosive },
  playerEvents = { onBurst },
  entities = {
    elementalRifle, selectorRifle, modalRifle,
    { canonicalName = "rifle_squad", components = { behavior = {
      initial = "fire", moveSpeed = 3,
      activities = { fire = { animation = "walk", motion = "hold", action = { attack = spray } } },
      transitions = {},
    } } },
  },
})
"#;

// A1: the Scripting surface example installs from TypeScript and from Luau and
// lowers to the same descriptors: modes inline with their names, the default
// and a `select` target by name, a route in `secondaryRoute`, the switch
// delay and `modeSelect` key, and the attack's weapon and mode by name.
#[test]
fn attack_mode_surface_example_lowers_identically_in_both_runtimes() {
    let ts = built_ts(
        "surface",
        &[
            ("start-script.ts", SURFACE_TS),
            ("damage-types.ts", DAMAGE_TYPES_TS),
        ],
    );
    let luau = built(
        "surface_luau",
        &[
            ("start-script.luau", SURFACE_LUAU),
            ("damage-types.luau", DAMAGE_TYPES_LUAU),
        ],
    );
    assert_eq!(ts.entities, luau.entities);
    // `attackMode.is` lowers to the mode-named leaf bind interns.
    assert_eq!(ts.player_events, luau.player_events);
    let [event] = ts.player_events.as_slice() else {
        panic!("one player event: {:?}", ts.player_events)
    };
    let crate::data_descriptors::PlayerEventTrigger::Edge { condition, .. } = &event.trigger else {
        panic!("an edge event: {event:?}")
    };
    assert_eq!(
        *condition,
        postretro_foundation::IrNode::Input {
            name: "player.inAttackMode:burst".to_owned(),
            owner: None,
        }
    );

    let entities = &ts.entities;
    assert_eq!(
        mode_names(entities, "elemental_rifle"),
        ["shockMode", "corrosiveMode"]
    );
    let elemental = entity(entities, "elemental_rifle").weapon.as_ref().unwrap();
    assert_eq!(elemental.secondary, None);
    assert_eq!(elemental.secondary_route, None);
    assert_eq!(elemental.default_mode_index(), Some(0));
    let corrosive_type = elemental.modes[1]
        .damage_type
        .as_ref()
        .expect("the corrosive mode names its type");
    assert_eq!(
        corrosive_type.0,
        serde_json::json!({ "kind": "damageType", "name": "corrosive" })
    );

    assert_eq!(
        mode_names(entities, "selector_rifle"),
        ["semi", "burst", "auto", "bolt"]
    );
    let selector = entity(entities, "selector_rifle").weapon.as_ref().unwrap();
    assert_eq!(selector.secondary, None, "a route leaves no activation");
    assert_eq!(selector.secondary_route, Some(AttackModeRoute::Cycle));
    assert_eq!(selector.default_mode.as_deref(), Some("semi"));
    assert_eq!(selector.mode_switch_ms, 250);
    assert_eq!(
        selector
            .sounds
            .as_ref()
            .and_then(|sounds| sounds.mode_select.as_deref()),
        Some("weapons/selector_click")
    );
    assert_eq!(selector.modes[0].label.as_deref(), Some("SEMI"));
    assert!(selector.modes[3].projectile.is_some() && selector.modes[3].splash.is_some());

    let modal = entity(entities, "modal_rifle").weapon.as_ref().unwrap();
    assert_eq!(
        modal.secondary_route,
        Some(AttackModeRoute::Select {
            mode: "longShot".to_string()
        })
    );
    assert_eq!(modal.modes[1].range_scale, Some(1.6));
    assert_eq!(
        modal.modes[0], selector.modes[1],
        "one `burst` declaration listed by two weapons installs as one mode"
    );

    let squad = entity(entities, "rifle_squad").behavior.as_ref().unwrap();
    let spray = &squad.attacks["spray"];
    assert_eq!(spray.weapon.as_deref(), Some("modal_rifle"));
    assert_eq!(spray.mode.as_deref(), Some("burst"));
}

/// A weapon descriptor with `fields` spliced in, in TypeScript and Luau.
fn ts_weapon_mod(preamble: &str, fields: &str) -> String {
    format!(
        r#"
import {{ activation, attackMode, defineAttack, defineAttackMode, defineEntity, defineMod }} from "postretro";
{preamble}
export default defineMod({{
  name: "M", id: "m", version: "1",
  entities: [{{ canonicalName: "rifle", components: {{ weapon: {{
    damage: 10, range: 20, resolution: "hitscan",
    primary: {{ trigger: "press", recoveryMs: 100, steps: [activation.shot()] }},
    {fields}
  }} }} }}],
}});
"#
    )
}

fn luau_weapon_mod(preamble: &str, fields: &str) -> String {
    format!(
        r#"
{preamble}
return defineMod({{
  name = "M", id = "m", version = "1",
  entities = {{ {{ canonicalName = "rifle", components = {{ weapon = {{
    damage = 10, range = 20, resolution = "hitscan",
    primary = {{ trigger = "press", recoveryMs = 100, steps = {{ activation.shot() }} }},
    {fields}
  }} }} }} }},
}})
"#
    )
}

#[test]
fn attack_mode_validation_rejects_a_non_handle_in_modes() {
    assert_both_reject(
        "non_handle",
        &ts_weapon_mod(
            r#"const semi = defineAttackMode("semi", {});"#,
            r#"modes: [semi, "burst"],"#,
        ),
        &luau_weapon_mod(
            r#"local semi = defineAttackMode("semi", {})"#,
            r#"modes = { semi, "burst" },"#,
        ),
        &["`components.weapon.modes[1]`", "bare string"],
    );
}

#[test]
fn attack_mode_validation_rejects_a_string_default_mode() {
    assert_both_reject(
        "string_default",
        &ts_weapon_mod(
            r#"const semi = defineAttackMode("semi", {});"#,
            r#"modes: [semi], defaultMode: "semi","#,
        ),
        &luau_weapon_mod(
            r#"local semi = defineAttackMode("semi", {})"#,
            r#"modes = { semi }, defaultMode = "semi","#,
        ),
        &["`components.weapon.defaultMode`", "bare string"],
    );
}

#[test]
fn attack_mode_validation_rejects_an_unknown_declaration_key() {
    assert_both_reject(
        "unknown_key",
        &ts_weapon_mod(
            r#"const semi = defineAttackMode("semi", { lable: "SEMI" } as any);"#,
            r#"modes: [semi],"#,
        ),
        &luau_weapon_mod(
            r#"local semi = defineAttackMode("semi", { lable = "SEMI" })"#,
            r#"modes = { semi },"#,
        ),
        &[
            "`components.weapon.modes[0].lable`",
            "not an attack-mode field",
        ],
    );
}

#[test]
fn attack_mode_validation_rejects_a_bad_luau_name() {
    let long = "m".repeat(65);
    for (index, name) in ["", long.as_str(), "bad name", "café"]
        .into_iter()
        .enumerate()
    {
        let luau = luau_weapon_mod(
            &format!(r#"local bad = defineAttackMode("{name}", {{}})"#),
            "modes = { bad },",
        );
        assert_build_rejects(
            &format!("bad_luau_name_{index}"),
            &[("start-script.luau", luau.as_str())],
            &["`components.weapon.modes[0].name`"],
        );
    }
}

#[test]
fn attack_mode_validation_rejects_a_select_route_to_an_unlisted_mode() {
    assert_both_reject(
        "unlisted_select",
        &ts_weapon_mod(
            r#"const semi = defineAttackMode("semi", {});
const auto = defineAttackMode("auto", {});
const bolt = defineAttackMode("bolt", {});"#,
            r#"modes: [semi, auto], secondary: attackMode.select(bolt),"#,
        ),
        &luau_weapon_mod(
            r#"local semi = defineAttackMode("semi", {})
local auto = defineAttackMode("auto", {})
local bolt = defineAttackMode("bolt", {})"#,
            r#"modes = { semi, auto }, secondary = attackMode.select(bolt),"#,
        ),
        &["`components.weapon.secondary`", "selects mode `bolt`"],
    );
    // A mode's own route is held to the same list.
    assert_both_reject(
        "unlisted_mode_select",
        &ts_weapon_mod(
            r#"const bolt = defineAttackMode("bolt", {});
const semi = defineAttackMode("semi", { secondary: attackMode.select(bolt) });
const auto = defineAttackMode("auto", {});"#,
            r#"modes: [semi, auto],"#,
        ),
        &luau_weapon_mod(
            r#"local bolt = defineAttackMode("bolt", {})
local semi = defineAttackMode("semi", { secondary = attackMode.select(bolt) })
local auto = defineAttackMode("auto", {})"#,
            r#"modes = { semi, auto },"#,
        ),
        &[
            "`components.weapon.modes[0].secondary`",
            "selects mode `bolt`",
        ],
    );
}

/// Two weapons listing `burst`, with the second weapon's `fields` appended.
fn ts_two_weapons(preamble: &str) -> String {
    format!(
        r#"
import {{ activation, defineAttackMode, defineMod }} from "postretro";
const shot = activation.shot();
{preamble}
const weapon = (canonicalName: string, mode: unknown) => ({{ canonicalName, components: {{ weapon: {{
  damage: 10, range: 20, resolution: "hitscan",
  primary: {{ trigger: "press", recoveryMs: 100, steps: [shot] }},
  modes: [mode],
}} }} }});
export default defineMod({{
  name: "M", id: "m", version: "1",
  entities: [weapon("rifle", first), weapon("carbine", second)],
}} as any);
"#
    )
}

fn luau_two_weapons(preamble: &str) -> String {
    format!(
        r#"
local shot = activation.shot()
{preamble}
local function weapon(canonicalName, mode)
  return {{ canonicalName = canonicalName, components = {{ weapon = {{
    damage = 10, range = 20, resolution = "hitscan",
    primary = {{ trigger = "press", recoveryMs = 100, steps = {{ shot }} }},
    modes = {{ mode }},
  }} }} }}
end
return defineMod({{
  name = "M", id = "m", version = "1",
  entities = {{ weapon("rifle", first), weapon("carbine", second) }},
}})
"#
    )
}

// Two declarations of one name across the mod fail load naming both sites.
#[test]
fn attack_mode_validation_rejects_differing_duplicate_declarations() {
    assert_both_reject(
        "differing",
        &ts_two_weapons(
            r#"const first = defineAttackMode("burst", { label: "BURST" });
const second = defineAttackMode("burst", { label: "SPRAY" });"#,
        ),
        &luau_two_weapons(
            r#"local first = defineAttackMode("burst", { label = "BURST" })
local second = defineAttackMode("burst", { label = "SPRAY" })"#,
        ),
        &[
            "`entities[1].components.weapon.modes[0]` (`carbine`)",
            "declares attack mode \"burst\" differently from",
            "`entities[0].components.weapon.modes[0]` (`rifle`)",
        ],
    );
    // Within one weapon, a default handle differing from the listed one of
    // its name fails at its own field.
    assert_both_reject(
        "differing_default",
        &ts_weapon_mod(
            r#"const semi = defineAttackMode("semi", { label: "SEMI" });
const other = defineAttackMode("semi", { label: "OTHER" });"#,
            r#"modes: [semi], defaultMode: other,"#,
        ),
        &luau_weapon_mod(
            r#"local semi = defineAttackMode("semi", { label = "SEMI" })
local other = defineAttackMode("semi", { label = "OTHER" })"#,
            r#"modes = { semi }, defaultMode = other,"#,
        ),
        &[
            "`components.weapon.defaultMode` declares attack mode \"semi\" differently from `components.weapon.modes[0]`",
        ],
    );
}

#[test]
fn attack_mode_validation_merges_equal_duplicate_declarations() {
    let preamble_ts = r#"const first = defineAttackMode("burst", { label: "BURST", rangeScale: 0.6 });
const second = defineAttackMode("burst", { label: "BURST", rangeScale: 0.6 });"#;
    let preamble_luau = r#"local first = defineAttackMode("burst", { label = "BURST", rangeScale = 0.6 })
local second = defineAttackMode("burst", { label = "BURST", rangeScale = 0.6 })"#;
    let ts = built_ts(
        "equal",
        &[("start-script.ts", &ts_two_weapons(preamble_ts))],
    );
    let luau = built(
        "equal_luau",
        &[("start-script.luau", &luau_two_weapons(preamble_luau))],
    );
    assert_eq!(ts.entities, luau.entities);
    let rifle = entity(&ts.entities, "rifle").weapon.as_ref().unwrap();
    let carbine = entity(&ts.entities, "carbine").weapon.as_ref().unwrap();
    assert_eq!(rifle.modes, carbine.modes, "one mode, listed twice");
}

// A cycle route on a weapon listing one mode, or none, and a select route on a
// weapon listing only its target install and act on nothing; an empty `modes`
// list installs as a weapon without modes.
#[test]
fn attack_mode_validation_installs_a_cycle_route_on_a_one_mode_weapon_inert() {
    let cases: [(&str, &str, &str); 4] = [
        (
            "one_mode_cycle",
            "modes: [semi], secondary: attackMode.cycle(),",
            "modes = { semi }, secondary = attackMode.cycle(),",
        ),
        (
            "no_modes_cycle",
            "secondary: attackMode.cycle(),",
            "secondary = attackMode.cycle(),",
        ),
        (
            "one_mode_select",
            "modes: [semi], secondary: attackMode.select(semi),",
            "modes = { semi }, secondary = attackMode.select(semi),",
        ),
        (
            "empty_modes",
            "modes: [], secondary: attackMode.cycle(),",
            "modes = {}, secondary = attackMode.cycle(),",
        ),
    ];
    for (label, ts_fields, luau_fields) in cases {
        let ts = built_ts(
            label,
            &[(
                "start-script.ts",
                &ts_weapon_mod(r#"const semi = defineAttackMode("semi", {});"#, ts_fields),
            )],
        );
        let luau = built(
            &format!("{label}_luau"),
            &[(
                "start-script.luau",
                &luau_weapon_mod(r#"local semi = defineAttackMode("semi", {})"#, luau_fields),
            )],
        );
        assert_eq!(ts.entities, luau.entities, "{label}");
        let weapon = entity(&ts.entities, "rifle").weapon.as_ref().unwrap();
        let route = weapon.secondary_route.as_ref().expect("the route installs");
        assert_eq!(weapon.secondary, None, "{label}");
        let names = weapon.modes.iter().map(|mode| mode.name.as_str());
        assert_eq!(
            route.target(names, weapon.default_mode_index()),
            None,
            "{label}: the route acts on nothing"
        );
        if label == "empty_modes" {
            assert!(weapon.modes.is_empty() && weapon.default_mode_index().is_none());
        }
    }
}

/// An NPC firing `attack`, declared in `preamble` beside a `rifle` weapon
/// listing `burst`.
fn ts_npc_mod(attack: &str) -> String {
    format!(
        r#"
import {{ activation, defineAttack, defineAttackMode, defineEntity, defineMod }} from "postretro";
const burst = defineAttackMode("burst", {{}});
const auto = defineAttackMode("auto", {{}});
const rifle = defineEntity({{ canonicalName: "rifle", components: {{ weapon: {{
  damage: 10, range: 20, resolution: "hitscan",
  primary: {{ trigger: "press", recoveryMs: 100, steps: [activation.shot()] }},
  modes: [burst],
}} }} }});
const shoot = defineAttack("shoot", {attack});
export default defineMod({{
  name: "M", id: "m", version: "1",
  entities: [rifle, {{ canonicalName: "trooper", components: {{ behavior: {{
    initial: "fire", moveSpeed: 3,
    attacks: [shoot],
    activities: {{ fire: {{ animation: "walk", motion: "hold", action: {{ attack: shoot }} }} }},
    transitions: {{}},
  }} }} }}],
}});
"#
    )
}

fn luau_npc_mod(attack: &str) -> String {
    format!(
        r#"
local burst = defineAttackMode("burst", {{}})
local auto = defineAttackMode("auto", {{}})
local rifle = defineEntity({{ canonicalName = "rifle", components = {{ weapon = {{
  damage = 10, range = 20, resolution = "hitscan",
  primary = {{ trigger = "press", recoveryMs = 100, steps = {{ activation.shot() }} }},
  modes = {{ burst }},
}} }} }})
local shoot = defineAttack("shoot", {attack})
return defineMod({{
  name = "M", id = "m", version = "1",
  entities = {{ rifle, {{ canonicalName = "trooper", components = {{ behavior = {{
    initial = "fire", moveSpeed = 3,
    attacks = {{ shoot }},
    activities = {{ fire = {{ animation = "walk", motion = "hold", action = {{ attack = shoot }} }} }},
    transitions = {{}},
  }} }} }} }},
}})
"#
    )
}

// The string form of `defineAttack`'s `weapon` retires in both runtimes.
#[test]
fn attack_mode_validation_rejects_a_string_attack_weapon() {
    assert_both_reject(
        "string_weapon",
        &ts_npc_mod(r#"{ weapon: "rifle" as any, standoffDistance: 6 }"#),
        &luau_npc_mod(r#"{ weapon = "rifle", standoffDistance = 6 }"#),
        &[
            "`components.behavior.attacks[0].weapon`",
            "bare string",
            "`defineEntity` value",
        ],
    );
}

// An attack's mode must be a handle its weapon lists, named at the attack.
#[test]
fn attack_mode_validation_rejects_an_attack_mode_its_weapon_does_not_list() {
    assert_both_reject(
        "unlisted_attack_mode",
        &ts_npc_mod(r#"{ weapon: rifle, mode: auto, standoffDistance: 6 }"#),
        &luau_npc_mod(r#"{ weapon = rifle, mode = auto, standoffDistance = 6 }"#),
        &[
            "`components.behavior.attacks[0].mode`",
            "attack `shoot`",
            "names attack mode \"auto\", which weapon `rifle` does not list",
        ],
    );
    assert_both_reject(
        "string_attack_mode",
        &ts_npc_mod(r#"{ weapon: rifle, mode: "burst" as any, standoffDistance: 6 }"#),
        &luau_npc_mod(r#"{ weapon = rifle, mode = "burst", standoffDistance = 6 }"#),
        &["`components.behavior.attacks[0].mode`", "bare string"],
    );
    // Listed, it lowers to the names the engine reads.
    let ts = built_ts(
        "listed_attack_mode",
        &[(
            "start-script.ts",
            &ts_npc_mod(r#"{ weapon: rifle, mode: burst, standoffDistance: 6 }"#),
        )],
    );
    let luau = built(
        "listed_attack_mode_luau",
        &[(
            "start-script.luau",
            &luau_npc_mod(r#"{ weapon = rifle, mode = burst, standoffDistance = 6 }"#),
        )],
    );
    assert_eq!(ts.entities, luau.entities);
    let shoot = &entity(&ts.entities, "trooper")
        .behavior
        .as_ref()
        .unwrap()
        .attacks["shoot"];
    assert_eq!(shoot.weapon.as_deref(), Some("rifle"));
    assert_eq!(shoot.mode.as_deref(), Some("burst"));
}

// A mode naming a damage type the mod does not list fails at its field.
#[test]
fn attack_mode_validation_rejects_an_unregistered_mode_damage_type() {
    assert_both_reject(
        "unregistered_type",
        &ts_weapon_mod(
            r#"import { defineDamageType } from "postretro";
const acid = defineDamageType({ health: 1 });
const semi = defineAttackMode("semi", { damageType: acid });"#,
            r#"modes: [semi],"#,
        ),
        &luau_weapon_mod(
            r#"local acid = defineDamageType("acid", { health = 1 })
local semi = defineAttackMode("semi", { damageType = acid })"#,
            r#"modes = { semi },"#,
        ),
        &["`entities[0].components.weapon.modes[0].damageType`"],
    );
}

// `attackMode.is` takes a handle: a bare name fails load in both runtimes.
#[test]
fn attack_mode_is_rejects_a_bare_name() {
    assert_both_reject(
        "is_bare_name",
        r#"
import { attackMode, becomes, defineMod, players } from "postretro";
export default defineMod({
  name: "Bad", id: "bad.is", version: "1",
  playerEvents: [players().on(becomes(attackMode.is("burst" as never)), ["x"])],
});
"#,
        r#"
local Postretro = require("postretro")
return defineMod({
  name = "Bad", id = "bad.is", version = "1",
  playerEvents = { Postretro.players():on(Postretro.becomes(Postretro.attackMode.is("burst")), { "x" }) },
})
"#,
        &["attackMode.is takes an attack-mode handle"],
    );
}

/// A rifle mod in both languages whose one mode takes `clips`, a literal of each.
fn posed_mods(clips_ts: &str, clips_luau: &str) -> (String, String) {
    (
        ts_weapon_mod(
            &format!(
                r#"const braced = defineAttackMode("braced", {{ clips: {clips_ts} }} as any);"#
            ),
            "modes: [braced],",
        ),
        luau_weapon_mod(
            &format!(r#"local braced = defineAttackMode("braced", {{ clips = {clips_luau} }})"#),
            "modes = { braced },",
        ),
    )
}

// The rifle has no `viewmodel`, on which a mode's `view` does nothing.
#[test]
fn a_mode_takes_an_idle_pose_for_each_view_on_any_weapon() {
    let cases = [
        (
            r#"{ view: { idle: { clip: "braced", crossfadeMs: 90 } }, body: { idle: { state: "rifle_braced" } } }"#,
            r#"{ view = { idle = { clip = "braced", crossfadeMs = 90 } }, body = { idle = { state = "rifle_braced" } } }"#,
            [Some("braced"), Some("rifle_braced")],
        ),
        (
            r#"{ view: { idle: { clip: "braced" } } }"#,
            r#"{ view = { idle = { clip = "braced" } } }"#,
            [Some("braced"), None],
        ),
        (
            r#"{ body: { idle: { state: "rifle_braced" } } }"#,
            r#"{ body = { idle = { state = "rifle_braced" } } }"#,
            [None, Some("rifle_braced")],
        ),
        (
            "{ view: {}, body: {} }",
            "{ view = {}, body = {} }",
            [None; 2],
        ),
    ];
    for (index, (clips_ts, clips_luau, expected)) in cases.into_iter().enumerate() {
        let (ts, luau) = posed_mods(clips_ts, clips_luau);
        let label = format!("mode_pose_{index}");
        let manifests = [
            built_ts(&label, &[("start-script.ts", ts.as_str())]),
            built(&label, &[("start-script.luau", luau.as_str())]),
        ];
        let [from_ts, from_luau] = manifests.map(|manifest| {
            let rifle = entity(&manifest.entities, "rifle").weapon.clone().unwrap();
            rifle.modes[0].clips.clone().expect("the mode has clips")
        });
        assert_eq!(from_ts, from_luau, "{label}");
        let view = from_ts.view.and_then(|view| view.idle);
        let body = from_ts.body.and_then(|body| body.idle);
        assert_eq!(view.as_ref().map(|idle| idle.clip.as_str()), expected[0]);
        assert_eq!(body.as_ref().map(|idle| idle.state.as_str()), expected[1]);
    }
}

#[test]
fn a_modes_pose_rejects_any_other_action_key_or_shape() {
    for (index, (clips_ts, clips_luau, path)) in [
        (
            r#"{ view: { fire: { clip: "fire" } } }"#,
            r#"{ view = { fire = { clip = "fire" } } }"#,
            "view.fire",
        ),
        (
            r#"{ body: { reload: { state: "reload" } } }"#,
            r#"{ body = { reload = { state = "reload" } } }"#,
            "body.reload",
        ),
        (
            r#"{ feet: { idle: { clip: "braced" } } }"#,
            r#"{ feet = { idle = { clip = "braced" } } }"#,
            "feet",
        ),
        (
            r#"{ view: { idle: { state: "braced" } } }"#,
            r#"{ view = { idle = { state = "braced" } } }"#,
            "view.idle.state",
        ),
        (
            r#"{ body: { idle: {} } }"#,
            r#"{ body = { idle = {} } }"#,
            "body.idle.state",
        ),
        (r#"{ view: "braced" }"#, r#"{ view = "braced" }"#, "view"),
    ]
    .into_iter()
    .enumerate()
    {
        let (ts, luau) = posed_mods(clips_ts, clips_luau);
        let path = format!("components.weapon.modes[0].clips.{path}`");
        assert_both_reject(&format!("bad_pose_{index}"), &ts, &luau, &["rifle", &path]);
    }
}
