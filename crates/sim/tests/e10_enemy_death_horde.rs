// Dev horde fixture through the production script, spawn and corpse lifecycle.
// See: context/lib/entity_model.md §7c and context/lib/scripting.md §12.

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::components::health::{
    DamageContext, DamageProducer, apply_damage_with_context,
};
use postretro_entities::components::spawner::SpawnerComponent;
use postretro_entities::{ComponentKind, EntityRegistry, ScriptCtx, SlotValue};
use postretro_foundation::DamagePayload;
use postretro_level_format::data_script::DataScriptSection;
use postretro_scripting_core::data_descriptors::LevelManifest;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::reaction_dispatch::{
    ProgressTracker, fire_named_event_with_sequences,
};
use postretro_scripting_core::reaction_registry::{
    ReactionPrimitiveRegistry, SystemReactionRegistry,
};
use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
use postretro_sim::impact_effects::run_end_of_frame_removal_pass;
use postretro_sim::impact_policy::ImpactPolicyRuntime;
use postretro_sim::npc_lifecycle::dispatch_entries;
use postretro_sim::scripting::builtins::{
    ClassnameDispatch, apply_classname_dispatch, register_builtins,
};
use postretro_sim::scripting::map_entity::MapEntity;
use postretro_sim::scripting_systems::system_reactions::{
    SystemReactionIrBindings, SystemStateSink, register_system_reaction_primitives,
};
use postretro_sim::sim::run_death_sweep_with_progress;
use postretro_sim::spawner::{SpawnContext, register_sequenced_spawner_primitives};

const BUDGET: usize = 8;
const WAVES: usize = 32;
const PER_WAVE: usize = 12;
const HORDE_HEALTH: f32 = 36.0;
const ARCHETYPE: &str = "e10_horde_enemy";
const KILLS: &str = "waves.kills";

fn dev_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev")
}

fn level_manifest(runtime: &ScriptRuntime, content: &Path, extension: &str) -> LevelManifest {
    let path = content.join(format!("scripts/e10-enemy-death-horde.{extension}"));
    let source = match extension {
        "luau" => fs::read_to_string(&path).unwrap(),
        _ => postretro_script_compiler::bundle_entry(&path).unwrap(),
    };
    runtime.run_data_script(
        &DataScriptSection {
            source_path: path.to_string_lossy().into_owned(),
            compiled_bytes: source.into_bytes(),
        },
        content,
    )
}

fn place_spawners(registry: &mut EntityRegistry) {
    let placements = [0, 1].map(|map_ordinal| MapEntity {
        map_ordinal: Some(map_ordinal),
        classname: "entity_spawner".to_string(),
        origin: Vec3::new(16.0 * map_ordinal as f32, 0.0, 0.0),
        angles: Vec3::ZERO,
        key_values: [
            ("archetype", ARCHETYPE),
            ("count", "6"),
            ("spawned_tags", "enemy e10-wave"),
        ]
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect(),
        tags: ["e10-wave-spawner", "e10-benchmark-auto"]
            .map(str::to_owned)
            .to_vec(),
    });
    let mut dispatch = ClassnameDispatch::new();
    register_builtins(&mut dispatch);
    apply_classname_dispatch(&placements, &dispatch, registry);
    let spawners: Vec<_> = registry
        .iter_with_kind(ComponentKind::Spawner)
        .map(|(id, _)| id)
        .collect();
    assert_eq!(spawners.len(), 2);
    for id in spawners {
        let mut component = registry
            .get_component::<SpawnerComponent>(id)
            .unwrap()
            .clone();
        component.resolved = true;
        registry.set_component(id, component).unwrap();
    }
}

#[test]
fn dev_horde_twins_lower_identically_and_bound_the_registry_across_waves() {
    let content = dev_root();
    let ctx = ScriptCtx::new();
    let mut primitives = PrimitiveRegistry::new();
    postretro_sim::scripting::primitives::register_all(&mut primitives, ctx.clone());
    let mut runtime =
        ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), &ctx).unwrap();
    // Bundle the real dev manifest in a temporary root. The identity gate
    // reads the committed dev ledger with its ordinary enforcement enabled.
    let mod_root = tempfile::tempdir().unwrap();
    fs::write(
        mod_root.path().join("start-script.js"),
        postretro_script_compiler::bundle_entry(&content.join("start-script.ts")).unwrap(),
    )
    .unwrap();
    fs::copy(
        content.join("identity.json"),
        mod_root.path().join("identity.json"),
    )
    .unwrap();
    runtime.run_mod_init(mod_root.path()).unwrap();
    assert!(runtime.store_identity().unwrap().slots.contains_key(KILLS));
    let mut dev_manifest = runtime.mod_manifest().unwrap().clone();
    dev_manifest.resolve_entity_faction_indices().unwrap();
    postretro_scripting_core::defense_vocabulary::commit_defense_vocabulary(
        &ctx,
        dev_manifest.defense.clone(),
    );
    let default_states = {
        let mut data = ctx.data_registry.borrow_mut();
        data.default_npc_life_states = dev_manifest.default_npc_life_states;
        data.replace_entity_types(dev_manifest.entities);
        data.default_npc_life_states.clone()
    };
    {
        let mut registry = ctx.registry.borrow_mut();
        registry.set_default_npc_life_states(default_states);
        registry.set_map_corpse_budget(Some(BUDGET as u32));
        place_spawners(&mut registry);
    }

    let ts = level_manifest(&runtime, &content, "ts");
    let luau = level_manifest(&runtime, &content, "luau");
    assert_eq!(ts, luau);
    assert_eq!(ts.events.len(), 1);
    assert_eq!(ts.npc_events.len(), 1);
    assert_eq!(ts.reactions.len(), 7);
    {
        let mut data = ctx.data_registry.borrow_mut();
        data.populate_level(ts.reactions, ts.crossings, &[]);
        data.level_npc_events = ts.npc_events;
    }

    let context = SpawnContext::default();
    let descriptor = ctx
        .data_registry
        .borrow()
        .entities
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(ARCHETYPE))
        .expect("dev registers the wave archetype")
        .clone();
    context.replace_level_data(
        [(ARCHETYPE.to_owned(), descriptor)].into_iter().collect(),
        None,
        &[],
    );
    let mut sequences = SequencedPrimitiveRegistry::new();
    register_sequenced_spawner_primitives(&mut sequences, ctx.clone(), context);
    let reactions = ReactionPrimitiveRegistry::new();
    let mut systems = SystemReactionRegistry::new();
    register_system_reaction_primitives(&mut systems);
    let bindings = Rc::new(std::cell::RefCell::new(SystemReactionIrBindings::default()));
    bindings
        .borrow_mut()
        .rebuild(&ctx.data_registry.borrow(), &ctx);
    SystemStateSink::install(&ctx, bindings);

    let mut impacts = ImpactPolicyRuntime::new(ctx.clone());
    impacts.replace_global_events(dev_manifest.events);
    impacts.replace_level_events(ts.events, &[]);
    let mut progress = ProgressTracker::new();
    let mut high_water = 0;
    for wave in 1..=WAVES {
        fire_named_event_with_sequences(
            "e10.spawnWave",
            &ctx.data_registry.borrow(),
            &sequences,
            &reactions,
            &systems,
            &ctx,
            None,
        );
        {
            let mut registry = ctx.registry.borrow_mut();
            let npcs: Vec<_> = registry
                .iter_with_kind(ComponentKind::Brain)
                .map(|(id, _)| id)
                .collect();
            high_water = high_water.max(registry.iter_with_kind(ComponentKind::Transform).count());
            assert_eq!(
                npcs.iter().filter(|&&id| !registry.npc_is_dead(id)).count(),
                PER_WAVE,
                "number of live NPCs in wave {wave}"
            );
            let hit = DamagePayload {
                amount: HORDE_HEALTH,
                impulse: Vec3::ZERO,
                damage_type: Some(registry.damage_type_index(Some("corrosive")).unwrap()),
            };
            // Apply the same group damage the benchmark switch fires. Old
            // corpses still receive the impact and keep their death poses.
            for target in npcs {
                assert!(apply_damage_with_context(
                    &mut registry,
                    target,
                    &hit,
                    DamageContext::new("applyDamage", DamageProducer::AppDrain),
                ));
            }
            impacts.evaluate_pending_in_registry(&mut registry);
        }
        run_death_sweep_with_progress(&ctx.registry, &mut progress, None);
        dispatch_entries(&ctx, &sequences, &reactions, &systems);
        {
            let mut registry = ctx.registry.borrow_mut();
            assert_eq!(registry.counted_corpse_count(), BUDGET);
            run_end_of_frame_removal_pass(&mut registry, |_| {});
            assert_eq!(
                registry.iter_with_kind(ComponentKind::Brain).count(),
                BUDGET
            );
        }
        assert_eq!(
            ctx.slot_table.borrow().get(KILLS).unwrap().value,
            Some(SlotValue::Number((wave * PER_WAVE) as f32)),
        );
    }
    assert_eq!(high_water, 2 + PER_WAVE + BUDGET);
}
