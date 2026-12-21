// Allegiance content through the production script runtime: content/dev's
// manifest and its faction-sentiment twins load their allegiance names from
// `postretro/combat`, the dev raiders keep their crossfire, and the
// `content/dev/scripts/mend-weapon.{ts,luau}` twins of the brief's Scripting
// surface example declare the same table, policy, reaction and weapon.
// Behavior through real hits is `sim::allegiance_dev_fixture_tests`.
// See: context/lib/entity_model.md §Components (Allegiance) · context/lib/scripting.md §7

use postretro_entities::{
    DEFAULT_ENEMY_FACTION_INDEX, FriendlyFireVerdict, LiveFriendlyFire, PLAYER_FACTION_INDEX,
    ReactionDescriptor,
};
use postretro_scripting_core::runtime::ModManifestResult;

use super::fluids_swim_surface_tests::{dev_content, dev_manifest, run_manifest, run_mod_root};

fn faction(manifest: &ModManifestResult, name: &str) -> f32 {
    manifest
        .factions
        .index_for_name(name)
        .unwrap_or_else(|| panic!("`{name}` is declared"))
}

fn reaction(manifest: &ModManifestResult, name: &str) -> ReactionDescriptor {
    manifest
        .reactions
        .iter()
        .find(|scoped| scoped.reaction.name == name)
        .map(|scoped| scoped.reaction.descriptor.clone())
        .unwrap_or_else(|| panic!("no reaction `{name}`"))
}

fn policy(manifest: &ModManifestResult, id: &str) -> Vec<serde_json::Value> {
    manifest
        .events
        .iter()
        .find(|event| event.id.ends_with(id))
        .map(|event| event.policy.clone())
        .unwrap_or_else(|| panic!("no impact event `{id}`"))
}

// D2 and the crossfire migration: content/dev loads from its new imports,
// raiders hurt raiders in full through their declared row, and the
// sentiment-allied cabal and resistance still hurt each other in full under
// the engine's cross-faction default, so the backstab content keeps working.
#[test]
fn dev_manifest_keeps_raider_crossfire_and_allied_cross_faction_damage() {
    let dev = dev_manifest();
    let live = LiveFriendlyFire::with_empty_overlay(&dev.factions);

    let raiders = faction(&dev, "crossfire.raiders");
    assert_eq!(
        live.verdict(raiders, raiders, None),
        FriendlyFireVerdict::IDENTITY
    );
    let sentinels = faction(&dev, "crossfire.sentinels");
    let peer = live.verdict(sentinels, sentinels, None);
    assert!(
        peer.is_reduced_to_nothing() && peer.passes,
        "an undeclared same-faction pair keeps the engine default"
    );

    let cabal = faction(&dev, "sentiment.cabal");
    let resistance = faction(&dev, "sentiment.resistance");
    for (from, to) in [(cabal, resistance), (resistance, cabal)] {
        assert!(
            dev.factions.sentiment(from, to) > 0.0,
            "allied by sentiment"
        );
        assert_eq!(live.verdict(from, to, None), FriendlyFireVerdict::IDENTITY);
    }
}

// F14: the Luau faction-sentiment twin takes its sentiment verbs from
// `require("postretro/combat")` and builds the same reactions content/dev's
// TypeScript twin does.
#[test]
fn faction_sentiment_luau_twin_loads_its_verbs_from_postretro_combat() {
    let mod_root = tempfile::tempdir().expect("temp mod root");
    let scripts = mod_root.path().join("scripts");
    std::fs::create_dir_all(&scripts).unwrap();
    for entry in std::fs::read_dir(dev_content().join("scripts")).unwrap() {
        let path = entry.unwrap().path();
        if path
            .extension()
            .is_some_and(|extension| extension == "luau")
        {
            std::fs::copy(&path, scripts.join(path.file_name().unwrap())).unwrap();
        }
    }
    std::fs::write(
        mod_root.path().join("start-script.luau"),
        r#"
local Combat = require("postretro/combat")
local FactionSentiment = require("./scripts/faction-sentiment.luau")
return defineMod({
  name = "faction-sentiment",
  id = "example.sentiment",
  version = "1",
  factions = {
    Combat.defineFaction(FactionSentiment.SENTIMENT_CABAL_FACTION),
    Combat.defineFaction(FactionSentiment.SENTIMENT_RESISTANCE_FACTION),
  },
  reactions = FactionSentiment.factionSentimentReactions,
  events = { FactionSentiment.factionSentimentBackstab },
  triggerEvents = FactionSentiment.factionSentimentTriggerEvents,
})
"#,
    )
    .unwrap();
    let luau = run_mod_root(mod_root.path()).expect("the Luau twin initializes");
    let dev = dev_manifest();

    for name in [
        "faction-sentiment.story-beat",
        "faction-sentiment.player-choice",
    ] {
        assert_eq!(reaction(&luau, name), reaction(&dev, name), "{name}");
    }
    assert_eq!(
        policy(&luau, "faction-sentiment.backstab"),
        policy(&dev, "faction-sentiment.backstab")
    );
}

fn ts_mend_weapon() -> ModManifestResult {
    let bundle =
        postretro_script_compiler::bundle_entry(&dev_content().join("scripts/mend-weapon.ts"))
            .expect("mend-weapon.ts bundles");
    run_manifest("start-script.js", &bundle).expect("TS twin initializes")
}

fn luau_mend_weapon() -> ModManifestResult {
    let source = std::fs::read_to_string(dev_content().join("scripts/mend-weapon.luau"))
        .expect("mend-weapon.luau reads");
    run_manifest("start-script.luau", &source).expect("Luau twin initializes")
}

// F14, F15: the Scripting surface example runs as a content/dev mod in both
// runtimes, importing from `postretro/combat`, and both twins declare the same
// friendly-fire table, mending policy, betrayal reaction and mend sidearm.
#[test]
fn mend_weapon_twins_run_as_mod_manifests_and_declare_the_same_surface() {
    let ts = ts_mend_weapon();
    let luau = luau_mend_weapon();

    assert_eq!(ts.factions, luau.factions, "one allegiance table");
    assert_eq!(ts.defense, luau.defense, "one registered vocabulary");
    assert_eq!(policy(&ts, "mending"), policy(&luau, "mending"));
    assert_eq!(
        reaction(&ts, "allegiance.betrayal"),
        reaction(&luau, "allegiance.betrayal")
    );
    let pistol = |manifest: &ModManifestResult| {
        manifest
            .entities
            .iter()
            .find(|entity| entity.canonical_name.as_deref() == Some("mend_pistol"))
            .expect("the mend sidearm is declared")
            .clone()
    };
    assert_eq!(pistol(&ts), pistol(&luau));
    let weapon = pistol(&ts).weapon.expect("a weapon");
    assert_eq!(weapon.damage, 12.0);
    assert_eq!(
        weapon
            .damage_type
            .expect("a damage type")
            .handle("damageType")
            .unwrap()
            .expect_damage_type()
            .unwrap(),
        "mend"
    );

    let live = LiveFriendlyFire::with_empty_overlay(&ts.factions);
    let drones = faction(&ts, "drones");
    let raiders = faction(&ts, "raiders");
    let mend = live.verdict(PLAYER_FACTION_INDEX, drones, Some("mend"));
    assert!(mend.registers && !mend.passes && mend.damage_scale == 0.0);
    let untyped = live.verdict(PLAYER_FACTION_INDEX, drones, None);
    assert!(untyped.is_reduced_to_nothing() && untyped.passes);
    let drone_shot = live.verdict(drones, PLAYER_FACTION_INDEX, None);
    assert!(drone_shot.is_reduced_to_nothing() && drone_shot.passes);
    assert_eq!(
        live.verdict(PLAYER_FACTION_INDEX, raiders, Some("mend")),
        FriendlyFireVerdict::IDENTITY
    );
    assert_eq!(
        live.verdict(raiders, raiders, None),
        FriendlyFireVerdict::IDENTITY
    );
    let peer = live.verdict(
        DEFAULT_ENEMY_FACTION_INDEX,
        DEFAULT_ENEMY_FACTION_INDEX,
        None,
    );
    assert!(
        peer.is_reduced_to_nothing() && !peer.passes,
        "Doom-style default: bodies block and nothing lands"
    );
}

// The manual co-op playtest's wiring (maps/allegiance-companion.map): the dev
// mod carries the example's table for its drone companion, a placeable
// `drone_companion` in the drones' faction, the mend sidearm, its policy and
// the betrayal reaction the map's switch fires. Bullets still pass a
// teammate, and every other dev pair keeps its table.
#[test]
fn dev_manifest_wires_the_drone_companion_playtest() {
    let mut dev = dev_manifest();
    dev.resolve_entity_faction_indices()
        .expect("every authored faction resolves");
    let example = ts_mend_weapon();
    let live = LiveFriendlyFire::with_empty_overlay(&dev.factions);
    let drones = faction(&dev, "drones");

    let companion = dev
        .entities
        .iter()
        .find(|entity| entity.canonical_name.as_deref() == Some("drone_companion"))
        .expect("the drone companion is declared");
    assert_eq!(companion.faction, Some(drones));
    assert!(companion.behavior.is_some() && companion.health.is_some());
    assert!(
        dev.entities
            .iter()
            .any(|entity| entity.canonical_name.as_deref() == Some("mend_pistol")),
        "the mend sidearm is a dev pickup"
    );
    assert_eq!(dev.factions.sentiment(drones, PLAYER_FACTION_INDEX), 1.0);
    assert_eq!(policy(&dev, "mending"), policy(&example, "mending"));
    assert_eq!(
        reaction(&dev, "allegiance.betrayal"),
        reaction(&example, "allegiance.betrayal")
    );

    for (from, to) in [
        (PLAYER_FACTION_INDEX, drones),
        (drones, PLAYER_FACTION_INDEX),
        (PLAYER_FACTION_INDEX, PLAYER_FACTION_INDEX),
    ] {
        let bullet = live.verdict(from, to, Some("ballistic"));
        assert!(
            bullet.is_reduced_to_nothing() && bullet.passes,
            "{from} → {to}"
        );
    }
    for to in [drones, PLAYER_FACTION_INDEX] {
        let mend = live.verdict(PLAYER_FACTION_INDEX, to, Some("mend"));
        assert!(mend.registers && !mend.passes && mend.damage_scale == 0.0);
    }
    assert_eq!(
        live.verdict(DEFAULT_ENEMY_FACTION_INDEX, drones, None),
        FriendlyFireVerdict::IDENTITY,
        "monsters hurt drones in full"
    );
}
