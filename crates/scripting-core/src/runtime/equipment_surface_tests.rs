//! File-backed E10 authoring fixture through the compiler and both mod-init VMs.
//! See: context/lib/scripting.md §2 and §12.

use super::{run_mod_init_luau, run_mod_init_quickjs};
use crate::primitives_registry::PrimitiveRegistry;
use crate::quickjs::{QuickJsConfig, QuickJsSubsystem};
use postretro_foundation::NumberOrIr;
use std::path::Path;

#[test]
fn npc_equipment_file_backed_surface_has_equal_twin_ir_and_valid_mod_graphs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev");
    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let directory = std::env::temp_dir().join(format!(
        "postretro-equipment-surface-{}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&directory).unwrap();
    for name in ["equipment-surface.ts", "defenses.ts", "damage-types.ts"] {
        std::fs::copy(root.join("scripts").join(name), directory.join(name)).unwrap();
    }
    let entry = directory.join("start-script.ts");
    std::fs::write(
        &entry,
        r#"
import { defineMod } from "postretro";
import { defineFaction } from "postretro/combat";
import { armor } from "./defenses";
import { ballistic } from "./damage-types";
import { equipmentSurfaceEntities, equipmentSurfaceReactions } from "./equipment-surface";
export default defineMod({ name: "EquipmentSurface", id: "equipment-surface", version: "1",
  factions: [defineFaction("rifle.troopers")], defenseLayers: [armor], damageTypes: [ballistic],
  entities: equipmentSurfaceEntities, reactions: equipmentSurfaceReactions });
"#,
    )
    .unwrap();
    let bundled = postretro_script_compiler::bundle_entry(&std::fs::canonicalize(&entry).unwrap())
        .expect("file-backed TS compiles");
    std::fs::remove_dir_all(&directory).unwrap();
    let subsystem =
        QuickJsSubsystem::new(&PrimitiveRegistry::new(), &QuickJsConfig::default()).unwrap();
    let js = run_mod_init_quickjs(&subsystem, &bundled, "equipment-surface.js")
        .expect("TS mod-init reads the fixture");
    let luau = run_mod_init_luau(
        &[],
        r#"
local sdk = require("postretro")
local combat = require("postretro/combat")
local fixture = require("./scripts/equipment-surface.luau")
local defenses = require("./scripts/defenses.luau")
local damageTypes = require("./scripts/damage-types.luau")
return sdk.defineMod({ name = "EquipmentSurface", id = "equipment-surface", version = "1",
  factions = { combat.defineFaction("rifle.troopers") }, defenseLayers = { defenses.armor },
  damageTypes = { damageTypes.ballistic },
  entities = fixture.equipmentSurfaceEntities, reactions = fixture.equipmentSurfaceReactions })
"#,
        "equipment-surface.luau",
        &root,
    )
    .expect("Luau mod-init reads the fixture");
    // The VM drains run only per-descriptor rules; `run_mod_init` adds this
    // mod-wide pass, which the shipped fixture must also pass.
    for entities in [&js.entities, &luau.entities] {
        crate::runtime::attack_availability::check_attack_availability(entities)
            .expect("the fixture's equipment and graphs pass the mod-wide checks");
    }
    assert_eq!(js.entities, luau.entities);
    assert_eq!(js.reactions, luau.reactions);
    assert_eq!(js.entity_faction_names, luau.entity_faction_names);
    assert_eq!(js.entities.len(), 5, "four of its own, and `fists`");
    let named = |name: &str| {
        let mut entities = js.entities.iter();
        entities
            .find(|entity| entity.canonical_name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("the fixture defines `{name}`"))
    };
    let grunt = named("equipment_surface_grunt");
    let sets = grunt.equipment.as_ref().unwrap();
    assert_eq!(
        sets.iter()
            .map(|entry| entry.set.name.as_str())
            .collect::<Vec<_>>(),
        ["rifleKit", "plasmaKit", "disarmedKit"]
    );
    assert!((sets[0].weight - 3.0).abs() < 1e-9);
    assert!(sets[2].weight.abs() < 1e-9);
    assert!(sets[2].set.weapons.is_empty());
    assert_eq!(sets[1].set.gear, ["visor"]);
    assert_eq!(sets[1].set.layers[0].layer, "armor");
    assert!((sets[1].set.layers[0].capacity - 40.0).abs() < 1e-9);
    assert_eq!(js.reactions.len(), 3);

    // The grunt again, quicker on the draw and in nothing else.
    let quickdraw = named("equipment_surface_quickdraw");
    let speed = quickdraw.weapon_speed.as_ref().unwrap();
    assert_eq!(speed.switch, Some(NumberOrIr::Literal(2.0)));
    assert_eq!(quickdraw.behavior, grunt.behavior);
    assert_eq!(quickdraw.mesh, grunt.mesh);
}
