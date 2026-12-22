// Tests: allegiance manifest fields through mod init in both runtimes.
// See: context/lib/scripting.md §2 · context/lib/entity_model.md §Components

use std::path::Path;

use super::{run_mod_init_luau, run_mod_init_quickjs};
use crate::data_descriptors::friendly_fire_row_from_json;
use crate::data_registry::{
    FriendlyFireDispatch, FriendlyFireVerdict, LiveFriendlyFire, PLAYER_FACTION_NAME,
};
use crate::primitives_registry::PrimitiveRegistry;
use crate::quickjs::{QuickJsConfig, QuickJsSubsystem};
use crate::runtime::ModManifestResult;
use postretro_entities::ReactionDescriptor;

const PLAYER: f32 = 0.0;
const DEFAULT_ENEMY: f32 = 1.0;
const DRONES: f32 = 2.0;
const RAIDERS: f32 = 3.0;

const JS_BASE: &str = "name: 'Allegiance', id: 'allegiance', version: '1', \
    factions: [{ name: 'drones' }, { name: 'raiders' }], \
    damageTypes: [{ kind: 'damageType', name: 'mend' }, { kind: 'damageType', name: 'bolt' }]";
const LUAU_BASE: &str = "name = 'Allegiance', id = 'allegiance', version = '1', \
    factions = { { name = 'drones' }, { name = 'raiders' } }, \
    damageTypes = { { kind = 'damageType', name = 'mend' }, { kind = 'damageType', name = 'bolt' } }";

fn load_js(fields: &str) -> Result<ModManifestResult, String> {
    let quickjs = QuickJsSubsystem::new(&PrimitiveRegistry::new(), &QuickJsConfig::default())
        .expect("QuickJS subsystem should initialize");
    run_mod_init_quickjs(
        &quickjs,
        &format!("globalThis.__postretroModManifest = {{ {JS_BASE}, {fields} }};"),
        "allegiance.js",
    )
    .map_err(|error| error.to_string())
}

fn load_luau(fields: &str) -> Result<ModManifestResult, String> {
    run_mod_init_luau(
        &[],
        &format!("return {{ {LUAU_BASE}, {fields} }}"),
        "allegiance.luau",
        Path::new("."),
    )
    .map_err(|error| error.to_string())
}

/// Both runtimes' manifests, each given its own spelling of the extra fields.
fn load_both(js_fields: &str, luau_fields: &str) -> [ModManifestResult; 2] {
    let js = load_js(js_fields).unwrap_or_else(|error| panic!("QuickJS manifest loads: {error}"));
    let luau =
        load_luau(luau_fields).unwrap_or_else(|error| panic!("Luau manifest loads: {error}"));
    assert_eq!(js.factions, luau.factions, "the runtimes' tables diverged");
    [js, luau]
}

fn refusals(js_fields: &str, luau_fields: &str) -> [String; 2] {
    let Err(js) = load_js(js_fields) else {
        panic!("QuickJS must refuse `{js_fields}`");
    };
    let Err(luau) = load_luau(luau_fields) else {
        panic!("Luau must refuse `{luau_fields}`");
    };
    [js, luau]
}

#[test]
fn friendly_fire_rows_name_reserved_factions_and_load_alike_in_both_runtimes() {
    let manifests = load_both(
        "friendlyFire: [
            { fromFaction: 'drones', toFaction: '@postretro.player', damage: 0 },
            { fromFaction: '@postretro.player', toFaction: 'drones', damage: 0,
              dispatch: [{ kind: 'damageType', name: 'mend' }] },
            { fromFaction: 'raiders', toFaction: 'raiders', damage: 1 },
            { fromFaction: '@postretro.default-enemy', toFaction: 'drones', damage: 0.5,
              knockback: 0, dispatch: false, shots: 'pass' },
        ]",
        "friendlyFire = {
            { fromFaction = 'drones', toFaction = '@postretro.player', damage = 0 },
            { fromFaction = '@postretro.player', toFaction = 'drones', damage = 0,
              dispatch = { { kind = 'damageType', name = 'mend' } } },
            { fromFaction = 'raiders', toFaction = 'raiders', damage = 1 },
            { fromFaction = '@postretro.default-enemy', toFaction = 'drones', damage = 0.5,
              knockback = 0, dispatch = false, shots = 'pass' },
        }",
    );
    for manifest in &manifests {
        let live = LiveFriendlyFire::with_empty_overlay(&manifest.factions);
        let mend = live.verdict(PLAYER, DRONES, Some("mend"));
        assert!(mend.registers && !mend.passes && mend.damage_scale == 0.0);
        let bolt = live.verdict(PLAYER, DRONES, Some("bolt"));
        assert!(bolt.is_reduced_to_nothing() && bolt.passes);
        let drone_shot = live.verdict(DRONES, PLAYER, None);
        assert!(drone_shot.is_reduced_to_nothing() && drone_shot.passes);
        assert_eq!(
            live.verdict(RAIDERS, RAIDERS, None),
            FriendlyFireVerdict::IDENTITY
        );
        assert_eq!(
            live.verdict(DEFAULT_ENEMY, DRONES, None),
            FriendlyFireVerdict {
                damage_scale: 0.5,
                knockback_scale: 0.0,
                registers: false,
                passes: true,
            }
        );
    }
}

#[test]
fn mod_default_rows_apply_to_unlisted_pairs() {
    let manifests = load_both(
        "friendlyFireDefaults: { sameFaction: { damage: 0, shots: 'stop' }, crossFaction: { damage: 0.5 } },
         friendlyFire: [{ fromFaction: 'raiders', toFaction: 'raiders', damage: 1 }]",
        "friendlyFireDefaults = { sameFaction = { damage = 0, shots = 'stop' }, crossFaction = { damage = 0.5 } },
         friendlyFire = { { fromFaction = 'raiders', toFaction = 'raiders', damage = 1 } }",
    );
    for manifest in &manifests {
        let live = LiveFriendlyFire::with_empty_overlay(&manifest.factions);
        for peers in [DEFAULT_ENEMY, DRONES] {
            let peer_shot = live.verdict(peers, peers, None);
            assert!(
                peer_shot.is_reduced_to_nothing() && !peer_shot.passes,
                "Doom-style crossfire: a peer's shot stops and deals nothing"
            );
        }
        assert_eq!(
            live.verdict(RAIDERS, RAIDERS, None),
            FriendlyFireVerdict::IDENTITY,
            "a listed pair keeps its own row"
        );
        let cross = live.verdict(DRONES, RAIDERS, None);
        assert_eq!((cross.damage_scale, cross.knockback_scale), (0.5, 0.5));
        assert!(cross.registers && !cross.passes);
    }

    for manifest in load_both("", "") {
        let live = LiveFriendlyFire::with_empty_overlay(&manifest.factions);
        let peer_shot = live.verdict(DEFAULT_ENEMY, DEFAULT_ENEMY, None);
        assert!(peer_shot.is_reduced_to_nothing() && peer_shot.passes);
        assert_eq!(
            live.verdict(DRONES, RAIDERS, None),
            FriendlyFireVerdict::IDENTITY
        );
    }
}

#[test]
fn sentiment_rows_load_without_tolerance_and_name_reserved_factions() {
    for mut manifest in load_both(
        "sentiment: [{ fromFaction: 'drones', toFaction: '@postretro.player', sentiment: 1 }],
         entities: [{ canonicalName: 'companion', components: { faction: '@postretro.player' } }]",
        "sentiment = { { fromFaction = 'drones', toFaction = '@postretro.player', sentiment = 1 } },
         entities = { { canonicalName = 'companion', components = { faction = '@postretro.player' } } }",
    ) {
        assert_eq!(manifest.sentiment[0].tolerance, None);
        assert_eq!(manifest.factions.sentiment(DRONES, PLAYER), 1.0);
        assert_eq!(manifest.factions.tolerance(DRONES, PLAYER), None);
        manifest
            .resolve_entity_faction_indices()
            .expect("an NPC may join the player faction");
        assert_eq!(manifest.entities[0].faction, Some(PLAYER));
    }
}

#[test]
fn allegiance_load_refusals_name_the_row() {
    let row = |extra: &str| {
        format!("friendlyFire: [{{ fromFaction: 'drones', toFaction: 'raiders', {extra} }}]")
    };
    let luau_row = |extra: &str| {
        format!("friendlyFire = {{ {{ fromFaction = 'drones', toFaction = 'raiders', {extra} }} }}")
    };
    let cases: Vec<(String, String, Vec<&str>)> = vec![
        (
            "friendlyFire: [{ fromFaction: 'drones', toFaction: 'ghosts', damage: 1 }]".to_string(),
            "friendlyFire = { { fromFaction = 'drones', toFaction = 'ghosts', damage = 1 } }"
                .to_string(),
            vec!["undeclared faction `ghosts`"],
        ),
        (
            row("damage: 0, dispatch: [{ kind: 'damageType', name: 'frost' }]"),
            luau_row("damage = 0, dispatch = { { kind = 'damageType', name = 'frost' } }"),
            vec!["from `drones` to `raiders`", "damage type `frost` is not registered"],
        ),
        (
            row("damage: 0, dispatch: ['mend']"),
            luau_row("damage = 0, dispatch = { 'mend' }"),
            vec!["from `drones` to `raiders`", "bare string"],
        ),
        (
            row("damage: 1, knockbak: 1"),
            luau_row("damage = 1, knockbak = 1"),
            vec!["from `drones` to `raiders`", "unknown key `knockbak`"],
        ),
        (
            row("knockback: 1"),
            luau_row("knockback = 1"),
            vec!["from `drones` to `raiders`", "missing required `damage`"],
        ),
        (
            row("damage: 0, dispatch: 'all'"),
            luau_row("damage = 0, dispatch = 'all'"),
            vec!["from `drones` to `raiders`", "`dispatch` must be true, false or a list"],
        ),
        (
            row("damage: -1"),
            luau_row("damage = -1"),
            vec!["from `drones` to `raiders`", "`damage` must be finite and >= 0"],
        ),
        (
            row("damage: 1, knockback: Infinity"),
            luau_row("damage = 1, knockback = math.huge"),
            vec!["`friendlyFire` invalid", "non-finite"],
        ),
        (
            row("damage: 1, shots: 'through'"),
            luau_row("damage = 1, shots = 'through'"),
            vec!["from `drones` to `raiders`", "`shots` must be \"pass\" or \"stop\""],
        ),
        (
            "friendlyFire: [
                { fromFaction: 'drones', toFaction: 'raiders', damage: 1 },
                { fromFaction: 'drones', toFaction: 'raiders', damage: 0 },
            ]"
            .to_string(),
            "friendlyFire = {
                { fromFaction = 'drones', toFaction = 'raiders', damage = 1 },
                { fromFaction = 'drones', toFaction = 'raiders', damage = 0 },
            }"
            .to_string(),
            vec!["duplicate friendly-fire row from `drones` to `raiders`"],
        ),
        (
            "friendlyFireDefaults: { sameFactoin: { damage: 0 } }".to_string(),
            "friendlyFireDefaults = { sameFactoin = { damage = 0 } }".to_string(),
            vec!["`friendlyFireDefaults`: unknown key `sameFactoin`"],
        ),
        (
            "friendlyFireDefaults: { crossFaction: { damage: 1, from: 'drones' } }".to_string(),
            "friendlyFireDefaults = { crossFaction = { damage = 1, from = 'drones' } }"
                .to_string(),
            vec!["`friendlyFireDefaults.crossFaction`: unknown key `from`"],
        ),
        (
            "friendlyFireDefaults: { sameFaction: { shots: 'pass' } }".to_string(),
            "friendlyFireDefaults = { sameFaction = { shots = 'pass' } }".to_string(),
            vec!["`friendlyFireDefaults.sameFaction`: missing required `damage`"],
        ),
        (
            "sentiment: [{ fromFaction: 'drones', toFaction: 'raiders', sentiment: 0, tolerance: Infinity }]"
                .to_string(),
            "sentiment = { { fromFaction = 'drones', toFaction = 'raiders', sentiment = 0, tolerance = math.huge } }"
                .to_string(),
            vec!["`sentiment[0]` values must be finite"],
        ),
        (
            "entities: [{ canonicalName: 'hero', components: { faction: 'drones', movement: {} } }]"
                .to_string(),
            "entities = { { canonicalName = 'hero', components = { faction = 'drones', movement = {} } } }"
                .to_string(),
            vec!["`components.faction` is refused on player descriptor `hero`"],
        ),
    ];
    for (js_fields, luau_fields, needles) in cases {
        for error in refusals(&js_fields, &luau_fields) {
            for needle in &needles {
                assert!(error.contains(*needle), "`{needle}` missing from: {error}");
            }
        }
    }

    let quickjs = QuickJsSubsystem::new(&PrimitiveRegistry::new(), &QuickJsConfig::default())
        .expect("QuickJS subsystem should initialize");
    let reserved_js = run_mod_init_quickjs(
        &quickjs,
        "globalThis.__postretroModManifest = { name: 'Reserved', id: 'reserved', version: '1', factions: [{ name: '@postretro.drones' }] };",
        "reserved.js",
    );
    let reserved_luau = run_mod_init_luau(
        &[],
        "return { name = 'Reserved', id = 'reserved', version = '1', factions = { { name = '@postretro.drones' } } }",
        "reserved.luau",
        Path::new("."),
    );
    for result in [reserved_js, reserved_luau] {
        let Err(error) = result else {
            panic!("an authored faction under `@postretro.` must be refused");
        };
        assert!(error.to_string().contains("reserved engine namespace"));
    }
}

// A `setFriendlyFire` step drained from a manifest reaction keeps its
// `dispatch` damage-type handles, so the frame-end drain reads the listed
// types by name.
#[test]
fn set_friendly_fire_step_keeps_dispatch_types_through_the_reaction_drain() {
    let manifests = load_both(
        "reactions: [defineReaction('drones.mend-only', [
            setFriendlyFire(playerFaction, 'drones', { damage: 0, dispatch: [{ kind: 'damageType', name: 'mend' }] }),
        ])]",
        "reactions = { (function()
            local Combat = require('postretro/combat')
            return defineReaction('drones.mend-only', {
              Combat.setFriendlyFire(Combat.playerFaction, 'drones', { damage = 0, dispatch = { { kind = 'damageType', name = 'mend' } } }),
            })
          end)() }",
    );
    for manifest in &manifests {
        let reaction = manifest
            .reactions
            .iter()
            .find(|scoped| scoped.reaction.name == "drones.mend-only")
            .expect("the reaction drains");
        let ReactionDescriptor::Sequence(steps) = &reaction.reaction.descriptor else {
            panic!("a step list drains as a sequence");
        };
        assert_eq!(steps[0].primitive, "setFriendlyFire");
        let args = steps[0].args.as_object().expect("step args are an object");
        assert_eq!(args["from"], PLAYER_FACTION_NAME);
        let row = friendly_fire_row_from_json(args, &["from", "to"], "step")
            .expect("the drained step parses as a row");
        assert_eq!(
            row.dispatch,
            Some(FriendlyFireDispatch::Types(vec!["mend".to_string()]))
        );
    }
}
