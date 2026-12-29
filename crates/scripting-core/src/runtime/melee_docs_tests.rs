//! The melee and enemy-attack examples `docs/scripting-reference.md` and
//! `docs/changelog.md` print, copied out as a modder would and loaded.
//! See: context/lib/scripting.md §2 (Attack-mode declarations)

use postretro_entities::{EntityTypeDescriptor, ScriptCtx};
use postretro_foundation::{QuickMeleeChoice, ViewmodelMotionGroup};

use super::mod_root_test_fixtures::{ModRoot, luau_table, player_movement, runtime};

fn doc(name: &str) -> String {
    let path = format!("{}/../../docs/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path)
        .expect("the document reads")
        .replace("\r\n", "\n")
}

/// The one fenced block of `doc` that contains `marker`, its indent removed.
fn block(doc: &str, marker: &str) -> String {
    let mut found = Vec::new();
    let mut open: Option<(usize, Vec<&str>)> = None;
    for line in doc.lines() {
        let fence = line.trim_start().starts_with("```");
        match &mut open {
            Some((_, lines)) if fence => {
                let text = lines.join("\n");
                if text.contains(marker) {
                    found.push(text);
                }
                open = None;
            }
            Some((indent, lines)) => lines.push(line.get(*indent..).unwrap_or("")),
            None if fence => open = Some((line.len() - line.trim_start().len(), Vec::new())),
            None => {}
        }
    }
    assert_eq!(found.len(), 1, "one block holds `{marker}`");
    found.pop().unwrap()
}

/// `text` up to `marker`, and from it on.
fn cut<'a>(text: &'a str, marker: &str) -> (&'a str, &'a str) {
    text.split_at(text.find(marker).unwrap_or_else(|| panic!("`{marker}`")))
}

fn write(root: &ModRoot, file: &str, source: String) {
    std::fs::write(root.0.join(file), source).unwrap();
}

/// The entities of the mod whose start script is `start` beside `files`.
fn load_ts(start: &str, files: Vec<(&str, String)>) -> Vec<EntityTypeDescriptor> {
    let authored = ModRoot::with_script("start-script.ts", start);
    for (file, source) in files {
        write(&authored, file, source);
    }
    let entry = std::fs::canonicalize(authored.0.join("start-script.ts")).unwrap();
    let bundled = postretro_script_compiler::bundle_entry(&entry).expect("the examples bundle");
    load(&ModRoot::with_script("start-script.js", &bundled))
}

fn load(root: &ModRoot) -> Vec<EntityTypeDescriptor> {
    let mut runtime = runtime(&ScriptCtx::new());
    runtime
        .run_mod_init(&root.0)
        .unwrap_or_else(|error| panic!("the examples load: {error}"));
    runtime.mod_manifest().unwrap().entities.clone()
}

fn find<'a>(entities: &'a [EntityTypeDescriptor], name: &str) -> &'a EntityTypeDescriptor {
    entities
        .iter()
        .find(|entity| entity.canonical_name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("{name} is declared"))
}

/// Each attack of `name`, with its strike's reach and damage.
fn strikes(entities: &[EntityTypeDescriptor], name: &str) -> Vec<(String, f32, f32)> {
    let attacks = &find(entities, name).behavior.as_ref().unwrap().attacks;
    attacks
        .iter()
        .filter_map(|(attack, params)| {
            let strike = params.strike.as_ref()?;
            Some((attack.clone(), strike.reach?, strike.damage?))
        })
        .collect()
}

fn named(expected: &[(&str, f32, f32)]) -> Vec<(String, f32, f32)> {
    expected
        .iter()
        .map(|&(name, reach, damage)| (name.to_string(), reach, damage))
        .collect()
}

/// What a reader supplies round an attack: an enemy that has it.
const HOLDER: &str = r#"
import { defineEntity } from "postretro";
const holder = (canonicalName, attacks) => defineEntity({
  canonicalName,
  components: {
    health: { max: 10 },
    behavior: {
      initial: "idle", moveSpeed: 3, attacks,
      activities: { idle: { animation: "idle", motion: "hold" } }, transitions: {},
    },
  },
});
"#;

const TOKENS: &str = r#"
import { defineAttackToken } from "postretro";
export const melee = defineAttackToken({ limit: 3 });
export const heavy = defineAttackToken({ limit: 1 });
"#;

#[test]
fn the_documented_melee_weapons_and_quick_melee_load() {
    let reference = doc("scripting-reference.md");
    let blade = block(&reference, "export const blade = defineEntity");
    let timed = block(&reference, r#"body: { state: "blade_slash" }"#);
    let quick = block(&reference, "quickMelee: club");
    let choices: Vec<&str> = quick
        .lines()
        .filter(|line| line.starts_with("inventory:"))
        .collect();
    assert_eq!(choices.len(), 3, "a weapon, the fists and none");
    let players: Vec<String> = choices
        .iter()
        .enumerate()
        .map(|(index, choice)| {
            format!(
                "const player{index} = defineEntity({{ canonicalName: \"player{index}\", \
                 components: {{ movement: MOVEMENT,\n{choice}\n}} }});"
            )
        })
        .collect();
    let start = format!(
        r#"import {{ defineEntity, defineMod }} from "postretro";
import {{ fists }} from "postretro";
import {{ blade }} from "./blade";
import {{ club }} from "./club";
import {{ quickMelee, freeShoulder }} from "./input";
const rifle = defineEntity({{ canonicalName: "rifle", components: {{ weapon: {{
  damage: 1, range: 50, resolution: "hitscan",
  primary: {{ trigger: "press", recoveryMs: 100, steps: [{{ kind: "shot" }}] }},
}} }} }});
{}
export default defineMod({{
  name: "Docs", id: "docs", version: "1",
  entities: [rifle, blade, club, player0, player1, player2],
  input: {{ commands: [quickMelee, freeShoulder] }},
}});
"#,
        players
            .join("\n")
            .replace("MOVEMENT", &player_movement().to_string())
    );
    let club = format!(
        r#"import {{ defineEntity, defineStrike }} from "postretro";
{timed}
export const club = defineEntity({{ canonicalName: "club", components: {{ weapon: {{
  damage: 20, range: 2, resolution: "melee", viewmodel: "models/club/view.gltf",
  primary: {{ trigger: "press", recoveryMs: 500, steps: [slash] }},
}} }} }});
"#
    );
    let entities = load_ts(
        &start,
        vec![
            ("blade.ts", blade),
            ("club.ts", club),
            (
                "input.ts",
                block(&reference, r#"configureCommand("quick_melee""#),
            ),
        ],
    );

    let blade = find(&entities, "blade").weapon.as_ref().unwrap();
    assert_eq!(blade.primary.steps.len(), 3, "the three-strike combo");
    assert_eq!(blade.modes.len(), 2, "two stances");
    let quick: Vec<String> = (0..3)
        .map(|index| {
            let player = find(&entities, &format!("player{index}"));
            format!("{:?}", player.inventory.as_ref().unwrap().quick_melee)
        })
        .collect();
    assert!(quick[0].contains("club"), "{quick:?}");
    assert!(quick[1].contains("fists"), "{quick:?}");
    assert!(
        !quick[2].contains("club") && !quick[2].contains("fists"),
        "{quick:?}"
    );
}

#[test]
fn the_documented_knockback_directions_load() {
    let examples = block(&doc("scripting-reference.md"), "// a sweep to the left");
    let clubs: Vec<String> = examples
        .lines()
        .enumerate()
        .map(|(index, knockback)| {
            format!(
                r#"const club{index} = defineEntity({{ canonicalName: "club{index}", components: {{ weapon: {{
  damage: 20, range: 2, resolution: "melee",
  primary: {{ trigger: "press", recoveryMs: 500, steps: [swing] }},
{knockback}
}} }} }});"#
            )
        })
        .collect();
    let start = format!(
        r#"import {{ defineEntity, defineMod, defineStrike }} from "postretro";
const swing = defineStrike({{ arc: 90 }});
{}
export default defineMod({{ name: "Docs", id: "docs", version: "1", entities: [club0, club1] }});
"#,
        clubs.join("\n")
    );
    let entities = load_ts(&start, Vec::new());
    let push = |name: &str| {
        let weapon = find(&entities, name).weapon.as_ref().unwrap();
        serde_json::to_value(weapon.knockback).unwrap()
    };
    assert_eq!(push("club0")["direction"]["forward"], 1.0);
    assert_eq!(push("club1")["direction"]["right"], -1.0);
}

#[test]
fn the_documented_enemy_attacks_load() {
    let reference = doc("scripting-reference.md");
    let changelog = doc("changelog.md");

    let strike_form = block(
        &reference,
        "const slam = defineAttack({ strike: smash, cooldownMs: 1800 });",
    );
    let weapon_form = block(&reference, "const cut = defineAttack({ weapon: blade");
    let draws = block(&reference, "const chip = defineAttack");
    let punch = block(&reference, "attackTurnFree(jab)");
    let stances = block(&reference, "const bellow = defineStance");
    let (stance_attacks, offense) = cut(&stances, "// The `offense` layer");
    let combo = block(&reference, "const quickJab = defineStrike");
    let leap = block(&reference, "const pounce = defineStrike");
    let migrated = block(&changelog, "const smash = defineStrike");
    let (_, migrated) = cut(&migrated, "// after");
    let states = "// In the archetype's mesh:";
    let whole = |marker: &str, name: &str| {
        let text = block(&reference, marker);
        assert_eq!(text.matches("\ndefineEntity({").count(), 1, "{name}");
        text.replace(
            "\ndefineEntity({",
            &format!("\nexport const {name} = defineEntity({{"),
        )
    };

    let files = vec![
        ("blade.ts", block(&reference, "export const blade = defineEntity")),
        ("budget.ts", TOKENS.to_string()),
        (
            "weapons.ts",
            r#"import { defineEntity } from "postretro";
export const enemyRifle = defineEntity({ canonicalName: "enemyRifle", components: { weapon: {
  damage: 1, range: 50, resolution: "projectile",
  projectile: { speed: 20, radius: 0.1, lifetimeMs: 1000, visual: { body: { kind: "sprite", sprite: "fx/bolt.png" } } },
  primary: { trigger: "press", recoveryMs: 100, steps: [{ kind: "shot" }] },
} } });
"#
            .to_string(),
        ),
        ("strike_form.ts", format!("{HOLDER}{strike_form}\nexport const a = holder(\"strikeForm\", [slam]);")),
        (
            "weapon_form.ts",
            format!(
                "{HOLDER}import {{ defineAttack }} from \"postretro\";\n{weapon_form}\n\
                 export const b = holder(\"weaponForm\", [shoot]);\n\
                 export const i = holder(\"bladeForm\", [cut]);"
            ),
        ),
        (
            "draws.ts",
            format!(
                "{HOLDER}import {{ defineAttack, defineStrike }} from \"postretro\";\n\
                 import {{ melee, heavy }} from \"./budget\";\n{draws}\n\
                 export const c = holder(\"draws\", [jab, slam, chip]);"
            ),
        ),
        (
            "punch.ts",
            format!(
                "import {{ defineEntity }} from \"postretro\";\n{punch}\n\
                 export const d = defineEntity({{ canonicalName: \"punch\", components: {{ health: {{ max: 1 }}, behavior }} }});"
            ),
        ),
        (
            "stances.ts",
            format!(
                "import {{ defineEntity }} from \"postretro\";\n{stance_attacks}\nconst layers = {{\n{offense}\n}};\n\
                 export const e = defineEntity({{ canonicalName: \"stances\", components: {{ health: {{ max: 1 }}, behavior: {{\n\
                 initial: \"engage\", moveSpeed: 3, transitions: {{}},\n\
                 activities: {{ engage: {{ animation: \"walk\", layers }} }} }} }} }});"
            ),
        ),
        (
            "combo.ts",
            format!(
                "{HOLDER}import {{ defineAttack, defineStance, defineStrike }} from \"postretro\";\n\
                 import {{ melee }} from \"./budget\";\n{}\nexport const f = holder(\"combo\", [combo]);",
                cut(&combo, states).0
            ),
        ),
        (
            "leap.ts",
            format!(
                "{HOLDER}import {{ defineAttack, defineStance, defineStrike }} from \"postretro\";\n\
                 import {{ heavy }} from \"./budget\";\n{}\nexport const g = holder(\"leap\", [leap]);",
                cut(&leap, states).0
            ),
        ),
        (
            "migrated.ts",
            format!(
                "{HOLDER}import {{ defineAttack, defineDamageType, defineStrike }} from \"postretro\";\n\
                 export const shock = defineDamageType({{ health: 2 }});\n{migrated}\n\
                 export const h = holder(\"migrated\", [slam]);"
            ),
        ),
        ("grunt.ts", whole("// its strike says what it hits.", "grunt")),
        ("brute.ts", whole("// Heavy fire while the slam is raised", "brute")),
    ];
    let start = r#"import { defineMod } from "postretro";
import { blade } from "./blade";
import { enemyRifle } from "./weapons";
import { melee, heavy } from "./budget";
import { a } from "./strike_form";
import { b, i } from "./weapon_form";
import { c } from "./draws";
import { d } from "./punch";
import { e } from "./stances";
import { f } from "./combo";
import { g } from "./leap";
import { h, shock } from "./migrated";
import { grunt } from "./grunt";
import { brute } from "./brute";
export default defineMod({
  name: "Docs", id: "docs", version: "1",
  attackTokens: [melee, heavy], damageTypes: [shock],
  entities: [blade, enemyRifle, a, b, i, c, d, e, f, g, h, grunt, brute],
});
"#;
    let entities = load_ts(start, files);

    let slam = named(&[("slam", 3.5, 14.0)]);
    assert_eq!(strikes(&entities, "strikeForm"), slam);
    assert_eq!(strikes(&entities, "migrated"), slam);
    assert_eq!(strikes(&entities, "weaponForm"), []);
    assert_eq!(
        strikes(&entities, "draws"),
        named(&[("chip", 2.0, 2.0), ("jab", 2.0, 8.0), ("slam", 3.5, 14.0)])
    );
    assert_eq!(strikes(&entities, "punch"), named(&[("jab", 2.0, 8.0)]));
    assert_eq!(
        strikes(&entities, "stances"),
        named(&[
            ("charge", 2.5, 18.0),
            ("lunge", 3.5, 10.0),
            ("slam", 3.5, 14.0),
            ("sweep", 3.5, 8.0),
        ])
    );
    assert_eq!(strikes(&entities, "combo"), named(&[("combo", 2.5, 5.0)]));
    assert_eq!(strikes(&entities, "leap"), named(&[("leap", 3.0, 20.0)]));
    assert_eq!(strikes(&entities, "grunt"), named(&[("swing", 2.0, 8.0)]));
    assert_eq!(strikes(&entities, "brute"), named(&[("slam", 2.0, 14.0)]));
}

#[test]
fn the_documented_luau_declarations_load() {
    let reference = doc("scripting-reference.md");
    let slash = block(&reference, r#"Postretro.defineStrike("slash""#);
    let stance = block(&reference, r#"defineStrike("slamStrike""#);
    let (slam, rows) = cut(&stance, "-- In `transitions`:");
    let source = format!(
        r#"local Postretro = require("postretro")
local defineStance, defineStrike, defineAttack = Postretro.defineStance, Postretro.defineStrike, Postretro.defineAttack
local brain = Postretro.brain
local melee = Postretro.defineAttackToken("melee", {{ limit = 3 }})
local heavy = Postretro.defineAttackToken("heavy", {{ limit = 1 }})
{slash}
local blade = Postretro.defineEntity({{ canonicalName = "blade", components = {{ weapon = {{
  damage = 30, range = 2, resolution = "melee",
  primary = {{ trigger = "press", recoveryMs = 700, steps = {{ slash }} }},
}} }} }})
local coil = defineStance("coil", {{ animation = "swipe_windup" }})
{slam}
local sweep = defineAttack("sweep", {{
  strike = defineStrike("sweepStrike", {{ arc = 180, reach = 3.5, damage = 8 }}),
  cooldownMs = 1200, beginningStance = overhead, release = {{ animation = "swipe_strike" }},
}})
local rows = {{
{rows}
  coil = {{ {{ to = "approach", when = brain.timeInActivityMs:ge(800) }} }},
  approach = {{ {{ to = overhead, when = brain.targetDistance:le(3.5) }} }},
}}
local brute = Postretro.defineEntity({{ canonicalName = "brute", components = {{
  health = {{ max = 1 }},
  behavior = {{
    initial = "approach", moveSpeed = 3, transitions = rows,
    activities = {{ approach = {{ animation = "walk" }}, flinch = {{ animation = "flinch", motion = "hold" }} }},
  }},
}} }})
local player = Postretro.defineEntity({{ canonicalName = "player", components = {{
  movement = {movement}, inventory = {{ loadout = {{ blade }} }},
}} }})
return Postretro.defineMod({{
  name = "Docs", id = "docs", version = "1",
  attackTokens = {{ melee, heavy }}, entities = {{ blade, brute, player }},
}})
"#,
        movement = luau_table(&player_movement())
    );
    let entities = load(&ModRoot::with_script("start-script.luau", &source));
    assert_eq!(
        find(&entities, "blade")
            .weapon
            .as_ref()
            .unwrap()
            .primary
            .steps
            .len(),
        1
    );
    assert!(strikes(&entities, "brute").contains(&("slam".to_string(), 3.5, 14.0)));
}

fn quick_of(entities: &[EntityTypeDescriptor], name: &str) -> QuickMeleeChoice {
    find(entities, name)
        .weapon
        .as_ref()
        .unwrap()
        .quick_melee
        .clone()
}

fn viewmodel<'a>(entities: &'a [EntityTypeDescriptor], name: &str) -> Option<&'a str> {
    let weapon = find(entities, name).weapon.as_ref().unwrap();
    weapon.viewmodel.as_deref()
}

#[test]
fn the_documented_quick_melee_recipes_load() {
    let reference = doc("scripting-reference.md");
    let start = r#"import { defineMod } from "postretro";
import { fist } from "./fist";
import { rifleButt, buttRifle } from "./butt_rifle";
import { offhandKnife, pistol } from "./knife_pistol";
export default defineMod({
  name: "Docs", id: "docs", version: "1",
  entities: [fist, rifleButt, buttRifle, offhandKnife, pistol],
});
"#;
    let recipe = |marker: &str| block(&reference, marker);
    let entities = load_ts(
        start,
        vec![
            ("fist.ts", recipe("// scripts/fist.ts")),
            ("butt_rifle.ts", recipe("// scripts/butt_rifle.ts")),
            ("knife_pistol.ts", recipe("// scripts/knife_pistol.ts")),
        ],
    );
    assert!(viewmodel(&entities, "fist").is_some());
    assert_eq!(
        quick_of(&entities, "buttRifle"),
        QuickMeleeChoice::Weapon("rifleButt".to_string())
    );
    assert_eq!(
        viewmodel(&entities, "rifleButt"),
        viewmodel(&entities, "buttRifle"),
        "a butt is the rifle's own model"
    );
    assert_eq!(
        quick_of(&entities, "pistol"),
        QuickMeleeChoice::Weapon("offhandKnife".to_string())
    );
    assert_ne!(
        viewmodel(&entities, "offhandKnife"),
        viewmodel(&entities, "pistol")
    );
    let motion = find(&entities, "pistol").weapon.as_ref().unwrap();
    let motion = motion.viewmodel_motion.unwrap();
    assert_eq!(motion.quick_melee, Some(ViewmodelMotionGroup::Off));

    let luau = format!(
        r#"local Postretro = require("postretro")
{}
local rifle = Postretro.defineEntity({{ canonicalName = "rifle", components = {{ weapon = {{
  damage = 1, range = 50, resolution = "hitscan", viewmodel = "models/rifle/view.gltf",
  primary = {{ trigger = "press", recoveryMs = 100, steps = {{ {{ kind = "shot" }} }} }},
  quickMelee = rifleButt,
}} }} }})
return Postretro.defineMod({{ name = "Docs", id = "docs", version = "1", entities = {{ rifleButt, rifle }} }})
"#,
        recipe(r#"Postretro.defineStrike("butt""#)
    );
    let luau = load(&ModRoot::with_script("start-script.luau", &luau));
    let butt = |entities: &[EntityTypeDescriptor]| find(entities, "rifleButt").weapon.clone();
    assert_eq!(butt(&luau), butt(&entities), "one butt in both languages");
}

#[test]
fn the_documented_wind_up_loads_alike_in_both_languages() {
    let reference = doc("scripting-reference.md");
    let ts = block(&reference, "const smash = defineStrike({ arc: 70");
    let (strike, primary) = cut(&ts, "primary: {");
    let start = format!(
        r#"import {{ defineEntity, defineMod, defineStrike }} from "postretro";
{strike}
const hammer = defineEntity({{ canonicalName: "hammer", components: {{ weapon: {{
  damage: 40, range: 2, resolution: "melee", viewmodel: "models/hammer/view.gltf",
  {primary}
}} }} }});
export default defineMod({{ name: "Docs", id: "docs", version: "1", entities: [hammer] }});
"#
    );
    let luau = format!(
        r#"local Postretro = require("postretro")
local smash = Postretro.defineStrike("smash", {{ arc = 70 }})
local hammer = Postretro.defineEntity({{ canonicalName = "hammer", components = {{ weapon = {{
  damage = 40, range = 2, resolution = "melee", viewmodel = "models/hammer/view.gltf",
  primary = {{ trigger = "press", recoveryMs = 900, steps = {{ smash }},
{}
  }},
}} }} }})
return Postretro.defineMod({{ name = "Docs", id = "docs", version = "1", entities = {{ hammer }} }})
"#,
        block(&reference, r#"body = { state = "hammer_windup" }"#)
    );
    let charge = |entities: Vec<EntityTypeDescriptor>| {
        let hammer = find(&entities, "hammer").weapon.as_ref().unwrap();
        hammer.primary.charge.clone().expect("a charge")
    };
    let in_ts = charge(load_ts(&start, Vec::new()));
    assert_eq!(in_ts.view.as_ref().unwrap().clip, "windup");
    assert_eq!(in_ts.body.as_ref().unwrap().state, "hammer_windup");
    let luau = load(&ModRoot::with_script("start-script.luau", &luau));
    assert_eq!(charge(luau), in_ts);
}
