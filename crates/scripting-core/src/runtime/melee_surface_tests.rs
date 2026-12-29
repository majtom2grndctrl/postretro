//! `defineStrike` and melee weapons through the shipped SDK in both languages,
//! on first load and on reload: one source per language, one set of descriptors.
//! See: context/lib/scripting.md §2 (Attack-mode declarations)

use postretro_entities::{EntityTypeDescriptor, ScriptCtx};
use postretro_foundation::{
    ActivationStepDescriptor, AttackModeRoute, FISTS_NAME, IrNode, IrValue, NumberOrIr,
    QuickMeleeChoice, ResolutionMode, StrikeDescriptor, StrikeSpanMs, WeaponActivationDescriptor,
    WeaponDescriptor,
};

use super::mod_root_test_fixtures::{ModRoot, luau_table, player_movement, reload, runtime};

fn ts_root(source: &str) -> ModRoot {
    let authored = ModRoot::with_script("start-script.ts", source);
    let entry = std::fs::canonicalize(authored.0.join("start-script.ts")).unwrap();
    let bundled = postretro_script_compiler::bundle_entry(&entry).expect("the source bundles");
    ModRoot::with_script("start-script.js", &bundled)
}

/// `root`'s entities on first load, and as a reload installs them.
fn load_twice(root: &ModRoot) -> Result<[Vec<EntityTypeDescriptor>; 2], String> {
    let ctx = ScriptCtx::new();
    let mut runtime = runtime(&ctx);
    runtime
        .run_mod_init(&root.0)
        .map_err(|error| error.to_string())?;
    let first = runtime.mod_manifest().unwrap().entities.clone();
    reload(&mut runtime, &ctx, root).expect("a mod that loads reloads");
    let reloaded = ctx.data_registry.borrow().entities.clone();
    for entity in &first {
        let name = entity.canonical_name.as_deref().expect("a named entity");
        // A reload also numbers modes and defers unloaded models.
        let action = |entity: &EntityTypeDescriptor| entity.weapon.clone().map(|w| w.primary);
        assert_eq!(action(find(&reloaded, name)), action(entity), "{name}");
    }
    Ok([first, reloaded])
}

fn load(root: &ModRoot) -> Result<Vec<EntityTypeDescriptor>, String> {
    load_twice(root).map(|[first, _]| first)
}

fn load_both(ts: &str, luau: &str) -> Vec<EntityTypeDescriptor> {
    let from_ts = load_twice(&ts_root(ts)).unwrap_or_else(|error| panic!("ts: {error}"));
    let from_luau = load_twice(&ModRoot::with_script("start-script.luau", luau))
        .unwrap_or_else(|error| panic!("luau: {error}"));
    assert_eq!(from_ts, from_luau);
    let [first, _] = from_ts;
    first
}

fn find<'a>(entities: &'a [EntityTypeDescriptor], name: &str) -> &'a EntityTypeDescriptor {
    entities
        .iter()
        .find(|entity| entity.canonical_name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("{name} is declared"))
}

fn weapon<'a>(entities: &'a [EntityTypeDescriptor], name: &str) -> &'a WeaponDescriptor {
    find(entities, name).weapon.as_ref().expect("a weapon")
}

fn strikes(action: &WeaponActivationDescriptor) -> Vec<&StrikeDescriptor> {
    action
        .steps
        .iter()
        .map(|step| match step {
            ActivationStepDescriptor::Strike(strike) => &**strike,
            other => panic!("a strike: {other:?}"),
        })
        .collect()
}

const EXAMPLE_TS: &str = include_str!("fixtures/melee-example.ts");
const EXAMPLE_LUAU: &str = include_str!("fixtures/melee-example.luau");

#[test]
fn the_melee_scripting_example_loads_to_the_same_descriptors_in_ts_and_luau() {
    let health = serde_json::json!({ "max": 100 });
    let entities = load_both(
        &EXAMPLE_TS
            .replace("MOVEMENT", &player_movement().to_string())
            .replace("HEALTH", &health.to_string()),
        &EXAMPLE_LUAU
            .replace("MOVEMENT", &luau_table(&player_movement()))
            .replace("HEALTH", &luau_table(&health)),
    );
    let blade = weapon(&entities, "blade");
    assert_eq!(blade.resolution, ResolutionMode::Melee);
    assert_eq!(blade.secondary, None);
    assert_eq!(blade.secondary_route, Some(AttackModeRoute::Cycle));

    let combo = strikes(&blade.primary);
    let [slash, again, overhead] = combo.as_slice() else {
        panic!("three strikes: {combo:?}")
    };
    assert_eq!(slash, again);
    assert_eq!(slash.name, "slash", "named by its binding");
    assert_eq!(slash.swing_ms, Some(400));
    let span = |start_ms, end_ms| Some(StrikeSpanMs { start_ms, end_ms });
    assert_eq!(slash.window, span(120, 200));
    assert_eq!(slash.chain, span(260, 650));
    assert_eq!(slash.knockback, None);
    assert_eq!(overhead.name, "overhead");
    assert!((overhead.reach.unwrap() - 2.6).abs() < f32::EPSILON);
    assert!((overhead.damage.unwrap() - 55.0).abs() < f32::EPSILON);
    assert!((overhead.knockback.unwrap().speed - 9.0).abs() < f32::EPSILON);

    let [high, low] = blade.modes.as_slice() else {
        panic!("two stances: {:?}", blade.modes)
    };
    assert_eq!((high.name.as_str(), &high.primary), ("highStance", &None));
    let rising = strikes(low.primary.as_ref().expect("the low stance swings"));
    assert_eq!(rising[0].name, "rising");

    let attacks = &find(&entities, "brute").behavior.as_ref().unwrap().attacks;
    let jab = attacks["jabAttack"].built_in_weapon().expect("it swings");
    assert_eq!(jab.resolution, ResolutionMode::Melee);
    let swing = strikes(&jab.primary)[0];
    assert_eq!((swing.damage, swing.reach), (Some(8.0), Some(2.0)));
    assert_eq!(attacks["jabAttack"].queue_distance(), Some(2.0));
    assert_eq!(attacks["leap"].queue_distance(), Some(50.0));

    let inventory = find(&entities, "player").inventory.as_ref().unwrap();
    assert_eq!(inventory.loadout, ["blade"]);
    assert_eq!(inventory.quick_melee_weapon(), Some(FISTS_NAME));

    let speed = find(&entities, "player").weapon_speed.as_ref().unwrap();
    assert_eq!(speed.switch, None);
    assert_eq!(speed.reload, None);
    assert_eq!(
        speed.attack,
        Some(NumberOrIr::Ir(IrNode::Add {
            a: Box::new(IrNode::Input {
                name: "skills.fury".to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(1.0),
            }),
        }))
    );
}

/// Both languages' `fists` state the weapon the engine registers.
#[test]
fn the_sdks_fists_is_the_weapon_every_mod_registers() {
    let entities = load_both(
        r#"
import { defineEntity, defineMod, fists } from "postretro";
const clone = defineEntity({ canonicalName: "clone", components: fists.components });
export default defineMod({ name: "Melee", id: "melee", version: "1", entities: [clone] });
"#,
        r#"
local clone = defineEntity({ canonicalName = "clone", components = fists.components })
return defineMod({ name = "Melee", id = "melee", version = "1", entities = { clone } })
"#,
    );
    let sdk = weapon(&entities, "clone");
    assert_eq!(sdk, weapon(&entities, FISTS_NAME));
    let punch = strikes(&sdk.primary)[0];
    assert_eq!((sdk.damage, sdk.range, punch.arc), (15.0, 2.0, 90.0));
}

#[test]
fn the_luau_type_test_loads_as_a_mod() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../sdk/type-tests/luau/e16-melee.luau"
    );
    let source = std::fs::read_to_string(path).expect("the type test reads");
    let entities = load(&ModRoot::with_script("start-script.luau", &source))
        .unwrap_or_else(|error| panic!("{error}"));
    let combo = strikes(&weapon(&entities, "blade").primary);
    assert_eq!(combo[0], strikes(&weapon(&entities, "club").primary)[0]);
    let quick = |name| {
        find(&entities, name)
            .inventory
            .as_ref()
            .unwrap()
            .quick_melee_weapon()
    };
    assert_eq!(quick("player"), Some("club"));
    assert_eq!(quick("medic"), None);
    let rifle = weapon(&entities, "rifle");
    assert_eq!(
        rifle.quick_melee,
        QuickMeleeChoice::Weapon("club".to_string())
    );
    let wind_up = rifle.primary.charge.as_ref().unwrap();
    assert_eq!(wind_up.view.as_ref().unwrap().clip, "windup");
    assert_eq!(wind_up.body.as_ref().unwrap().state, "windup");
    assert_eq!(
        weapon(&entities, "relic").quick_melee,
        QuickMeleeChoice::Off
    );
}

/// A mod of one melee weapon per step list in `actions`, after `prelude`.
fn ts_mod(prelude: &str, actions: &[&str]) -> String {
    let weapons: Vec<String> = actions
        .iter()
        .enumerate()
        .map(|(index, steps)| {
            format!(
                r#"defineEntity({{ canonicalName: "weapon{index}", components: {{ weapon: {{
  resolution: "melee", damage: 10, range: 2,
  primary: {{ trigger: "press", recoveryMs: 0, steps: [{steps}] }},
}} }} }})"#
            )
        })
        .collect();
    format!(
        r#"import {{ activation, defineAttackMode, defineDamageType, defineEntity, defineMod, defineStrike }} from "postretro";
const steel = defineDamageType({{ health: 1 }});
{prelude}
export default defineMod({{ name: "Melee", id: "melee", version: "1", damageTypes: [steel], entities: [{}] }});
"#,
        weapons.join(", ")
    )
}

/// The Luau twin of [`ts_mod`].
fn luau_mod(prelude: &str, actions: &[&str]) -> String {
    let weapons: Vec<String> = actions
        .iter()
        .enumerate()
        .map(|(index, steps)| {
            format!(
                r#"defineEntity({{ canonicalName = "weapon{index}", components = {{ weapon = {{
  resolution = "melee", damage = 10, range = 2,
  primary = {{ trigger = "press", recoveryMs = 0, steps = {{ {steps} }} }},
}} }} }})"#
            )
        })
        .collect();
    format!(
        r#"local steel = defineDamageType("steel", {{ health = 1 }})
{prelude}
return defineMod({{ name = "Melee", id = "melee", version = "1", damageTypes = {{ steel }}, entities = {{ {} }} }})
"#,
        weapons.join(", ")
    )
}

#[test]
fn a_strike_handle_carries_fluent_scales_and_is_shared_between_weapons() {
    let entities = load_both(
        &ts_mod(
            r#"const heavy = defineStrike({
  arc: 90, damageType: steel, chain: { startMs: 0, endMs: 100 },
  scale: { damage: activation.charge.times(5).plus(1), range: 1.5 },
});
const other = defineStrike("heavy", { arc: 45 });"#,
            &["heavy, heavy, other", "heavy"],
        ),
        &luau_mod(
            r#"local heavy = defineStrike("heavy", {
  arc = 90, damageType = steel, chain = { startMs = 0, endMs = 100 },
  scale = { damage = activation.charge:times(5):plus(1), range = 1.5 },
})
local other = defineStrike("heavy", { arc = 45 })"#,
            &["heavy, heavy, other", "heavy"],
        ),
    );
    let combo = strikes(&weapon(&entities, "weapon0").primary);
    let [heavy, again, other] = combo.as_slice() else {
        panic!("three strikes: {combo:?}")
    };
    assert_eq!(heavy, again);
    assert_eq!(heavy.name, other.name);
    assert_ne!(heavy, other);
    assert_eq!(strikes(&weapon(&entities, "weapon1").primary), [*heavy]);
    assert!(heavy.damage_type.is_some());
    assert!(
        matches!(heavy.scale.damage, NumberOrIr::Ir(IrNode::Add { .. })),
        "{:?}",
        heavy.scale
    );
    assert_eq!(heavy.scale.range, NumberOrIr::Literal(1.5));
}

#[test]
fn steps_take_strike_handles_and_nothing_that_only_names_one() {
    let step = "components.weapon.primary.steps[0]";
    for (ts, luau, needles) in [
        ("\"slash\"", "\"slash\"", [step, "`defineStrike`"]),
        ("slash.name", "slash.name", [step, "`defineStrike`"]),
        (
            "defineAttackMode(\"slash\", {})",
            "defineAttackMode(\"slash\", {})",
            [step, "`attackMode`"],
        ),
        (
            "activation.shot()",
            "activation.shot()",
            ["components.weapon.primary.steps", "`defineStrike`"],
        ),
    ] {
        let from_ts = load(&ts_root(&ts_mod(
            "const slash = defineStrike({ arc: 90 });",
            &[ts],
        )));
        let from_luau = load(&ModRoot::with_script(
            "start-script.luau",
            &luau_mod(
                "local slash = defineStrike(\"slash\", { arc = 90 })",
                &[luau],
            ),
        ));
        for (language, outcome) in [("ts", from_ts), ("luau", from_luau)] {
            let error = outcome.expect_err(ts);
            for needle in needles {
                assert!(error.contains(needle), "{language} {ts}: {error}");
            }
        }
    }
}

#[test]
fn a_strike_without_a_name_says_how_to_give_it_one() {
    // An inline call has no binding to take a name from, and Luau never does.
    let ts = load(&ts_root(&ts_mod("", &["defineStrike({ arc: 90 })"])));
    let luau = load(&ModRoot::with_script(
        "start-script.luau",
        &luau_mod("", &["defineStrike({ arc = 90 })"]),
    ));
    for (outcome, reason) in [
        (ts, "defineStrike without an explicit name"),
        (luau, "defineStrike needs its name"),
    ] {
        let error = outcome.expect_err(reason);
        assert!(error.contains(reason), "{error}");
    }
}

#[test]
fn define_entity_refuses_a_quick_melee_that_is_no_weapon_value() {
    for block in ["inventory", "weapon"] {
        for choice in ["\"club\"", "true"] {
            let ts = format!(
                r#"import {{ defineEntity, defineMod }} from "postretro";
const holder = defineEntity({{ canonicalName: "holder", components: {{ {block}: {{ quickMelee: {choice} }} }} }});
export default defineMod({{ name: "Melee", id: "melee", version: "1", entities: [holder] }});
"#
            );
            let luau = format!(
                r#"local holder = defineEntity({{ canonicalName = "holder", components = {{ {block} = {{ quickMelee = {choice} }} }} }})
return defineMod({{ name = "Melee", id = "melee", version = "1", entities = {{ holder }} }})
"#
            );
            for root in [
                ts_root(&ts),
                ModRoot::with_script("start-script.luau", &luau),
            ] {
                let error = load(&root).expect_err(choice);
                let expected =
                    format!("components.{block}.quickMelee: pass the weapon's defineEntity value");
                assert!(error.contains(&expected), "{choice}: {error}");
            }
        }
    }
}
