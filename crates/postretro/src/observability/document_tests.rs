// The output document: what the dump selects, what it caps, and the bytes it
// serializes to.
// See: context/lib/testing_guide.md

use super::*;
use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::{ComponentKind, EntityId, EntityRegistry, Transform};
use postretro_level_loader::{CellData, CellLocatorChild};
use std::collections::HashMap;

fn test_world(cell_count: usize) -> LevelWorld {
    let cells = (0..cell_count)
        .map(|_| CellData {
            bounds_min: Vec3::ZERO,
            bounds_max: Vec3::ONE,
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
            is_solid: false,
            is_exterior: false,
            is_drawable: false,
        })
        .collect();
    LevelWorld::new_visibility_only(
        cells,
        Vec::new(),
        CellLocatorChild::Cell(0),
        Vec::new(),
        Vec::new(),
        false,
    )
    .expect("empty-portal observability fixture is valid")
}

fn health(max: f32) -> HealthComponent {
    HealthComponent {
        max,
        current: max,
        hitbox: None,
        death_handled: false,
        pending_kill_credit: None,
        zone_multipliers: HashMap::new(),
        contributor_ledger: Default::default(),
    }
}

fn spawn_with_health(reg: &mut EntityRegistry, tags: &[&str], max: f32) -> EntityId {
    let id = reg.spawn(Transform::default());
    if !tags.is_empty() {
        reg.set_tags(id, tags.iter().map(|t| t.to_string()).collect())
            .unwrap();
    }
    reg.set_component_value(id, ComponentValue::Health(health(max)))
        .unwrap();
    id
}

fn dump_for_component(kind: &str) -> DumpSpec {
    DumpSpec {
        component: Some(kind.to_string()),
        ..DumpSpec::default()
    }
}

#[test]
fn component_filter_selects_only_matching_kind() {
    let mut reg = EntityRegistry::new();
    let with_health = spawn_with_health(&mut reg, &[], 100.0);
    // A second entity carrying only a Transform — must not appear in a
    // health dump.
    let _bare = reg.spawn(Transform::default());

    let selection = apply_dump(&reg, &dump_for_component("health")).unwrap();
    assert_eq!(selection.records.len(), 1);
    assert_eq!(selection.records[0].entity, with_health.to_raw());
    assert_eq!(selection.records[0].component.kind(), ComponentKind::Health);
    assert_eq!(selection.truncated, 0);
}

#[test]
fn tag_filter_keeps_only_tagged_entities() {
    let mut reg = EntityRegistry::new();
    let tagged = spawn_with_health(&mut reg, &["enemy"], 50.0);
    let _untagged = spawn_with_health(&mut reg, &[], 50.0);

    let dump = DumpSpec {
        component: Some("health".to_string()),
        tag: Some("enemy".to_string()),
        ..DumpSpec::default()
    };
    let selection = apply_dump(&reg, &dump).unwrap();
    assert_eq!(selection.records.len(), 1);
    assert_eq!(selection.records[0].entity, tagged.to_raw());
    assert_eq!(selection.records[0].tags, vec!["enemy".to_string()]);
}

#[test]
fn entity_id_allowlist_restricts_to_listed_ids() {
    let mut reg = EntityRegistry::new();
    let a = spawn_with_health(&mut reg, &[], 10.0);
    let _b = spawn_with_health(&mut reg, &[], 10.0);
    let c = spawn_with_health(&mut reg, &[], 10.0);

    let dump = DumpSpec {
        component: Some("health".to_string()),
        entities: Some(vec![a.to_raw(), c.to_raw()]),
        ..DumpSpec::default()
    };
    let selection = apply_dump(&reg, &dump).unwrap();
    let ids: Vec<u32> = selection.records.iter().map(|r| r.entity).collect();
    assert_eq!(ids, vec![a.to_raw(), c.to_raw()]);
}

#[test]
fn none_component_filter_dumps_every_component_of_every_entity() {
    let mut reg = EntityRegistry::new();
    // One entity with Transform (implicit) + Health => two component records.
    let _id = spawn_with_health(&mut reg, &[], 20.0);

    let selection = apply_dump(&reg, &DumpSpec::default()).unwrap();
    let kinds: HashSet<ComponentKind> = selection
        .records
        .iter()
        .map(|r| r.component.kind())
        .collect();
    assert!(kinds.contains(&ComponentKind::Transform));
    assert!(kinds.contains(&ComponentKind::Health));
}

#[test]
fn cap_truncates_and_reports_omitted_count() {
    let mut reg = EntityRegistry::new();
    for _ in 0..5 {
        spawn_with_health(&mut reg, &[], 10.0);
    }
    let dump = DumpSpec {
        component: Some("health".to_string()),
        cap: 2,
        ..DumpSpec::default()
    };
    let selection = apply_dump(&reg, &dump).unwrap();
    assert_eq!(selection.records.len(), 2, "capped to the limit");
    assert_eq!(selection.truncated, 3, "omitted count reported explicitly");
}

#[test]
fn apply_dump_surfaces_unknown_component_kind() {
    let reg = EntityRegistry::new();
    let dump = DumpSpec {
        component: Some("not_real".to_string()),
        ..DumpSpec::default()
    };
    assert_eq!(
        apply_dump(&reg, &dump),
        Err(DumpError::UnknownComponentKind("not_real".to_string()))
    );
}

#[test]
fn build_document_carries_out_of_frame_two_categories() {
    let reg = EntityRegistry::new();
    let doc = build_output_document(
        "content/dev/maps/x.prl",
        42,
        &reg,
        &DumpSpec::default(),
        &test_world(0),
        vec![],
        None,
    )
    .unwrap();

    assert_eq!(doc.map, "content/dev/maps/x.prl");
    assert_eq!(doc.ticks_run, 42);
    assert!(doc.cell_visibility.is_none());
    assert_eq!(doc.out_of_frame.absent_headless, vec!["ui".to_string()]);
    assert_eq!(
        doc.out_of_frame.present_not_dumped,
        vec![
            "collision_geometry".to_string(),
            "mover_geometry".to_string(),
            "hit_zones".to_string(),
            "trigger_evaluation".to_string(),
            "event_reactions".to_string(),
            "player_events".to_string(),
            "state_crossings".to_string(),
            "reaction_waits".to_string(),
            "system_commands".to_string(),
            "player_respawns".to_string(),
            "teleporter_commands".to_string(),
            "level_seams".to_string(),
            "ghost_links".to_string(),
            "mover_auto_close".to_string(),
            "effect_animation".to_string(),
            "engine_slots".to_string(),
        ]
    );
}

#[test]
fn batch_document_carries_no_capture_key() {
    let document = build_output_document(
        "m.prl",
        1,
        &EntityRegistry::new(),
        &DumpSpec::default(),
        &test_world(0),
        vec![],
        None,
    )
    .unwrap();
    let json = serde_json::to_value(&document).unwrap();
    assert!(json.get("capture").is_none(), "{json}");
}

#[cfg(all(feature = "observability", feature = "capture"))]
#[test]
fn capture_run_document_is_marked_and_drops_only_what_the_run_plays() {
    let batch = OutOfFrame::headless();
    let mut document = build_output_document(
        "m.prl",
        1,
        &EntityRegistry::new(),
        &DumpSpec::default(),
        &test_world(0),
        vec![],
        None,
    )
    .unwrap();
    document.mark_capture_run();

    let json = serde_json::to_value(&document).unwrap();
    assert_eq!(json["capture"], serde_json::json!(true));
    assert_eq!(document.out_of_frame.absent_headless, batch.absent_headless);
    let played: Vec<&str> = batch
        .present_not_dumped
        .iter()
        .filter(|name| !document.out_of_frame.present_not_dumped.contains(name))
        .map(String::as_str)
        .collect();
    assert_eq!(played, ["ghost_links", "effect_animation"]);
    assert_eq!(
        document.out_of_frame.present_not_dumped.len(),
        batch.present_not_dumped.len() - played.len(),
        "a capture run declares nothing a batch run does not"
    );
}

#[cfg(feature = "observability")]
#[test]
fn slot_dump_keeps_mod_and_player_slots_and_withholds_undriven_engine_slots() {
    use postretro_entities::slot_table::{ReplicationScope, SlotRecord, SlotSchema, SlotType};

    let mut slots = SlotTable::new();
    for (name, slot_type, default) in [
        ("run.xp", SlotType::Number, Some(SlotValue::Number(25.0))),
        (
            "run.alarm",
            SlotType::Boolean,
            Some(SlotValue::Boolean(true)),
        ),
        ("run.unset", SlotType::Number, None),
        (
            "run.marks",
            SlotType::Array,
            Some(SlotValue::Array(vec![1.0, 2.5])),
        ),
    ] {
        let record = SlotRecord::new(SlotSchema {
            slot_type,
            default,
            range: None,
            persist: false,
            readonly: false,
            ownership: SlotOwnership::Mod,
            network: ReplicationScope::None,
            per_owner: false,
            accumulate: None,
        });
        slots
            .insert(name.to_string(), record)
            .expect("fixture slot inserts");
    }
    slots
        .get_mut("player.health")
        .expect("the engine catalog declares player.health")
        .write_value(Some(SlotValue::Number(75.0)));

    let dump = slot_dump(&slots);

    assert_eq!(dump["run.xp"], serde_json::json!(25.0));
    assert_eq!(dump["run.alarm"], serde_json::json!(true));
    assert_eq!(dump["run.unset"], serde_json::Value::Null);
    assert_eq!(dump["run.marks"], serde_json::json!([1.0, 2.5]));
    assert_eq!(dump["player.health"], serde_json::json!(75.0));
    // Declared by the catalog, so the filter is what hides them.
    for withheld in ["options.invertY", "session.hostPassword", "screen.flash"] {
        assert!(slots.get(withheld).is_some(), "{withheld} is declared");
        assert!(!dump.contains_key(withheld), "{withheld} was dumped");
    }
}

#[test]
fn build_document_omits_events_when_flag_off() {
    let reg = EntityRegistry::new();
    let events = vec![TickEventRecord {
        tick: 0,
        death: vec!["enemy_died".to_string()],
        ..TickEventRecord::default()
    }];
    let dump = DumpSpec {
        events: false,
        ..DumpSpec::default()
    };
    let doc = build_output_document(
        "m.prl",
        1,
        &reg,
        &dump,
        &test_world(0),
        events.clone(),
        None,
    )
    .unwrap();
    assert!(doc.events.is_empty(), "events suppressed when flag off");

    let dump_on = DumpSpec::default();
    let doc_on =
        build_output_document("m.prl", 1, &reg, &dump_on, &test_world(0), events, None).unwrap();
    assert_eq!(doc_on.events.len(), 1);
}

#[test]
fn build_document_omits_strikes_when_flag_off() {
    let mut reg = EntityRegistry::new();
    let blade = serde_json::from_value(serde_json::json!({
        "damage": 1, "range": 2, "resolution": "melee",
        "primary": { "trigger": "press", "recoveryMs": 500, "steps": [
            { "kind": "strike", "name": "poke", "arc": 20 },
        ] },
    }))
    .unwrap();
    let mut timings = postretro_foundation::StrikeTimings::default();
    timings.add_weapon("blade", &blade, &|_| None);
    reg.set_strike_timings(timings, Default::default());
    let strikes = |on: bool| {
        let dump = DumpSpec {
            strikes: on,
            ..DumpSpec::default()
        };
        build_output_document("m.prl", 1, &reg, &dump, &test_world(0), vec![], None)
            .unwrap()
            .strikes
    };
    assert_eq!(strikes(false), None);
    assert_eq!(strikes(true).unwrap()[0].strike, "poke");
}

#[test]
fn build_document_truncation_surfaces_on_the_document() {
    let mut reg = EntityRegistry::new();
    for _ in 0..4 {
        spawn_with_health(&mut reg, &[], 10.0);
    }
    let dump = DumpSpec {
        component: Some("health".to_string()),
        cap: 1,
        ..DumpSpec::default()
    };
    let doc = build_output_document("m.prl", 1, &reg, &dump, &test_world(0), vec![], None).unwrap();
    assert_eq!(doc.entities.len(), 1);
    assert_eq!(doc.truncated, 3);
}

#[test]
fn cell_visibility_dump_uses_conservative_fallback_for_missing_section() {
    let reg = EntityRegistry::new();
    let dump = DumpSpec {
        cell_visibility: true,
        ..DumpSpec::default()
    };

    let world = test_world(3);
    let doc = build_output_document("m.prl", 1, &reg, &dump, &world, vec![], None).unwrap();
    assert_eq!(
        doc.cell_visibility,
        Some(CellVisibilityDump {
            component_ids: vec![0, 0, 0],
            coupled_pairs: vec![],
        })
    );
}

#[test]
fn coupled_pair_records_sort_and_preserve_integer_grades() {
    let pairs = [
        CoupledCellPair {
            cell_a: 1,
            cell_b: 2,
            distance: 200,
            aperture: 20,
        },
        CoupledCellPair {
            cell_a: 0,
            cell_b: 2,
            distance: 100,
            aperture: 10,
        },
        CoupledCellPair {
            cell_a: 0,
            cell_b: 1,
            distance: 50,
            aperture: 5,
        },
        CoupledCellPair {
            cell_a: 2,
            cell_b: 2,
            distance: 999,
            aperture: 999,
        },
    ];

    let dump = loaded_cell_visibility_dump(&[0, 0, 1], pairs.iter());
    assert_eq!(
        dump,
        CellVisibilityDump {
            component_ids: vec![0, 0, 1],
            coupled_pairs: vec![
                CoupledCellPairRecord {
                    cell_a: 0,
                    cell_b: 1,
                    distance: Some(50),
                    aperture: Some(5),
                },
                CoupledCellPairRecord {
                    cell_a: 0,
                    cell_b: 2,
                    distance: Some(100),
                    aperture: Some(10),
                },
                CoupledCellPairRecord {
                    cell_a: 1,
                    cell_b: 2,
                    distance: Some(200),
                    aperture: Some(20),
                },
            ],
        }
    );

    let json = super::super::to_deterministic_json(&dump).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["coupled_pairs"][0]["distance"], serde_json::json!(50));
    assert_eq!(value["coupled_pairs"][0]["aperture"], serde_json::json!(5));
    assert!(
        value["coupled_pairs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|pair| pair["distance"].is_u64() && pair["aperture"].is_u64())
    );

    let reversed_json = super::super::to_deterministic_json(&loaded_cell_visibility_dump(
        &[0, 0, 1],
        pairs.iter().rev(),
    ))
    .unwrap();
    assert_eq!(json, reversed_json);
}

#[test]
fn output_document_serializes_deterministically() {
    // End-to-end: a document whose dumped Health carries a multi-entry
    // zone-multiplier map must serialize byte-identically across two builds
    // with different map insertion order.
    fn doc_with_multipliers(order: &[(&str, f32)]) -> OutputDocument {
        let mut reg = EntityRegistry::new();
        let id = reg.spawn(Transform::default());
        let mut zone_multipliers = HashMap::new();
        for (tag, factor) in order {
            zone_multipliers.insert((*tag).to_string(), *factor);
        }
        reg.set_component_value(
            id,
            ComponentValue::Health(HealthComponent {
                max: 100.0,
                current: 100.0,
                hitbox: None,
                death_handled: false,
                pending_kill_credit: None,
                zone_multipliers,
                contributor_ledger: Default::default(),
            }),
        )
        .unwrap();
        build_output_document(
            "m.prl",
            10,
            &reg,
            &dump_for_component("health"),
            &test_world(0),
            vec![],
            None,
        )
        .unwrap()
    }

    let a = super::super::to_deterministic_json(&doc_with_multipliers(&[
        ("head", 2.0),
        ("leg", 0.5),
        ("torso", 1.0),
    ]))
    .unwrap();
    let b = super::super::to_deterministic_json(&doc_with_multipliers(&[
        ("torso", 1.0),
        ("head", 2.0),
        ("leg", 0.5),
    ]))
    .unwrap();
    assert_eq!(a, b);
}
