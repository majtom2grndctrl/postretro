use std::collections::BTreeMap;

use postretro_combat_model::CarriedState;
use postretro_entities::AmmoReserve;
use postretro_entities::components::inventory::WIELDABLE_SLOT_CAPACITY;
use postretro_foundation::Seat;

use super::*;
use crate::scripting::state_persistence::PersistedValue;

fn full_carried() -> CarriedState {
    let mut reserve = AmmoReserve::new();
    reserve.set_exact("shells", 13);
    reserve.set_exact("rockets", 0);
    let mut carried = CarriedState {
        health_current: Some(41.5),
        life_state: Some("downed".into()),
        reserve,
        active_slot: 2,
        layers: vec![("shield".into(), 30.25), ("armor".into(), 5.0)],
        ..CarriedState::default()
    };
    carried.wieldables[0] = Some("pistol".into());
    carried.wieldables[2] = Some("rocket_launcher".into());
    carried.magazines[0] = Some(4);
    carried.magazines[2] = Some(1);
    carried.modes[2] = Some("lob".into());
    carried
}

fn seat(carried: &CarriedState) -> SeatRecord {
    SeatRecord {
        claim: "0123456789abcdef0123456789abcdef".into(),
        name: "Vex".into(),
        per_owner: BTreeMap::from([("kxp".into(), PersistedValue::Number(12.0))]),
        loadout: LoadoutRecord::from_carried(Some(carried)),
    }
}

#[test]
fn character_file_round_trips_every_loadout_field() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("characters/0.json");
    let carried = full_carried();
    let document = LedgerDocument {
        seats: vec![seat(&carried)],
        ..LedgerDocument::default()
    };

    write_document(&path, &document).unwrap();
    let read = read_document(&path).unwrap().expect("the file exists");

    assert_eq!(read, document);
    let mut warnings = Vec::new();
    assert_eq!(
        read.seats[0].loadout.to_carried(&mut warnings),
        Some(carried)
    );
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn run_file_round_trips_level_checkpoint_slots_and_sentiment() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("runs/1.json");
    let document = LedgerDocument {
        level: Some(LevelRecord {
            catalog_id: "campaign-test".into(),
            checkpoint: Some("bridge".into()),
            seam: None,
        }),
        run: Some(RunRecord {
            character: "00112233445566778899aabbccddeeff".into(),
            saved_at: 1_700_000_000,
        }),
        slots: BTreeMap::from([("kgen".into(), PersistedValue::Boolean(true))]),
        faction_sentiment: BTreeMap::from([(
            "@postretro.player".into(),
            BTreeMap::from([("gangers".into(), -0.5)]),
        )]),
        ..LedgerDocument::default()
    };

    write_document(&path, &document).unwrap();

    assert_eq!(read_document(&path).unwrap(), Some(document));
}

// E25 Ckpt 6: a run level record with no seam record, a seam record without a
// pose, and one with a pose each round-trip; a run file written before the
// seam record existed loads as no seam.
#[test]
fn run_level_record_round_trips_with_and_without_seam_and_pose() {
    let dir = tempfile::tempdir().unwrap();
    let pose = SeamPoseRecord {
        offset: [1.0, 1.25, -0.5],
        view_yaw: 0.4,
        view_pitch: -0.2,
    };
    for (index, seam) in [
        None,
        Some(SeamCheckpointRecord { pose: None }),
        Some(SeamCheckpointRecord { pose: Some(pose) }),
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.path().join(format!("runs/{index}.json"));
        let document = LedgerDocument {
            level: Some(LevelRecord {
                catalog_id: "seam-destination".into(),
                checkpoint: Some("door".into()),
                seam: seam.clone(),
            }),
            ..LedgerDocument::default()
        };
        write_document(&path, &document).unwrap();
        let read = read_document(&path).unwrap().unwrap();
        assert_eq!(read, document, "seam {seam:?}");
    }

    let before_seams = r#"{"version":1,"level":{"catalogId":"e1m2","checkpoint":"bridge"}}"#;
    let document = LedgerDocument::from_slice(before_seams.as_bytes()).unwrap();
    assert_eq!(
        document.level,
        Some(LevelRecord {
            catalog_id: "e1m2".into(),
            checkpoint: Some("bridge".into()),
            seam: None,
        })
    );
}

#[test]
fn empty_loadout_restores_no_carry() {
    let mut warnings = Vec::new();
    assert_eq!(LoadoutRecord::default().to_carried(&mut warnings), None);
    assert!(LoadoutRecord::from_carried(None).is_empty());
}

// A player who died with nothing in hand is no fresh character, who would get the
// mod's loadout again.
#[test]
fn a_character_file_of_empty_hands_restores_empty_hands() {
    let fallen = CarriedState {
        health_current: Some(0.0),
        life_state: Some("down".into()),
        ..CarriedState::default()
    };
    let record = LoadoutRecord::from_carried(Some(&fallen)).for_character_file();
    let written = serde_json::to_vec(&record).unwrap();
    let read: LoadoutRecord = serde_json::from_slice(&written).unwrap();
    let carried = read.to_carried(&mut Vec::new()).expect("empty hands");
    assert_eq!((carried.health_current, carried.life_state), (None, None));
    assert!(carried.wieldables.iter().all(Option::is_none));
}

#[test]
fn unknown_ledger_section_is_ignored_and_rewritten_byte_for_byte() {
    let section = r#"{"maps":{"e1m2":[1, 2.50, "x"]},  "note":"kept"}"#;
    let source = format!(r#"{{"version":1,"slots":{{"kworld":3}},"revisited":{section}}}"#);

    let document = LedgerDocument::from_slice(source.as_bytes()).unwrap();
    assert_eq!(
        document.unknown_sections().collect::<Vec<_>>(),
        ["revisited"]
    );
    assert_eq!(
        document.slots.get("kworld"),
        Some(&PersistedValue::Number(3.0))
    );

    let rewritten = String::from_utf8(document.to_vec().unwrap()).unwrap();
    assert!(
        rewritten.contains(&format!(r#""revisited": {section}"#)),
        "the unknown section keeps its bytes: {rewritten}"
    );
    assert_eq!(
        LedgerDocument::from_slice(rewritten.as_bytes()).unwrap(),
        document
    );
}

#[test]
fn unsupported_or_unparsable_documents_are_errors() {
    for (source, unsupported) in [
        (r#"{"version":999}"#, true),
        (r#"{"version":0}"#, true),
        (r#"{"version":1,"seats":"not a list"}"#, false),
        ("not json", false),
        (r#"{"slots":{}}"#, false),
    ] {
        let error = LedgerDocument::from_slice(source.as_bytes()).unwrap_err();
        assert_eq!(
            matches!(error, SaveFileError::UnsupportedVersion(_)),
            unsupported,
            "{source}: {error}"
        );
    }
}

#[test]
fn character_file_past_capacity_loads_in_range_part() {
    let mut record = LoadoutRecord::from_carried(Some(&full_carried()));
    let past = WIELDABLE_SLOT_CAPACITY + 2;
    record.wieldables.resize(past, None);
    record.wieldables.push(Some("railgun".into()));
    record.magazines.resize(past - 1, None);
    record.magazines.push(Some(9));
    record.active_slot = past;

    let mut warnings = Vec::new();
    let carried = record.to_carried(&mut warnings).unwrap();

    assert_eq!(carried.wieldables[0].as_deref(), Some("pistol"));
    assert_eq!(carried.wieldables[2].as_deref(), Some("rocket_launcher"));
    assert_eq!(carried.magazines[2], Some(1));
    assert_eq!(carried.active_slot, 0);
    assert_eq!(warnings.len(), 3, "{warnings:?}");
}

#[test]
fn save_killed_before_rename_keeps_previous_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("world.json");
    let before = LedgerDocument {
        slots: BTreeMap::from([("kworld".into(), PersistedValue::Number(1.0))]),
        ..LedgerDocument::default()
    };
    write_document(&path, &before).unwrap();
    let bytes = std::fs::read(&path).unwrap();

    let after = LedgerDocument {
        slots: BTreeMap::from([("kworld".into(), PersistedValue::Number(2.0))]),
        ..LedgerDocument::default()
    };
    // The process dies after the temporary file is written.
    drop(stage_document(&path, &after).unwrap());

    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert_eq!(read_document(&path).unwrap(), Some(before));
}

fn world(value: f64) -> LedgerDocument {
    LedgerDocument {
        slots: BTreeMap::from([("kworld".into(), PersistedValue::Number(value))]),
        ..LedgerDocument::default()
    }
}

#[test]
fn slot_files_live_under_the_mod_directory() {
    let dir = SaveDir::new(std::path::Path::new("/data"), "dev");
    assert_eq!(
        dir.character_path(2),
        std::path::Path::new("/data/dev/characters/2.json")
    );
    assert_eq!(
        dir.run_path(0),
        std::path::Path::new("/data/dev/runs/0.json")
    );
    assert_eq!(
        dir.world_path(),
        std::path::Path::new("/data/dev/world.json")
    );
    assert_eq!(
        dir.selection_path(),
        std::path::Path::new("/data/dev/selection.json")
    );
}

#[test]
fn unreadable_slot_reads_occupied_and_not_readable() {
    let dir = tempfile::tempdir().unwrap();
    let saves = SaveDir::new(dir.path(), "dev");
    let future = saves.character_path(0);
    std::fs::create_dir_all(future.parent().unwrap()).unwrap();
    std::fs::write(&future, br#"{"version":999,"seats":[]}"#).unwrap();
    let garbled = saves.character_path(1);
    std::fs::write(&garbled, b"{ not json").unwrap();
    let older = saves.run_path(0);
    write_document(&older, &world(3.0)).unwrap();

    for path in [&future, &garbled] {
        let slot = read_slot(path);
        assert_eq!(slot, SlotFile::Unreadable);
        assert!(slot.is_occupied());
        assert!(slot.document().is_none());
    }
    assert_eq!(read_slot(&saves.character_path(2)), SlotFile::Empty);
    assert_eq!(read_slot(&older), SlotFile::Occupied(Box::new(world(3.0))));

    delete_slot(&future).unwrap();
    assert_eq!(read_slot(&future), SlotFile::Empty);
}

#[test]
fn slots_are_independent_and_delete_touches_one_file() {
    let dir = tempfile::tempdir().unwrap();
    let saves = SaveDir::new(dir.path(), "dev");
    let paths = [
        saves.character_path(0),
        saves.character_path(1),
        saves.run_path(0),
        saves.run_path(1),
    ];
    for (index, path) in paths.iter().enumerate() {
        write_document(path, &world(index as f64)).unwrap();
    }
    let before: Vec<Vec<u8>> = paths
        .iter()
        .map(|path| std::fs::read(path).unwrap())
        .collect();

    write_document(&paths[1], &world(10.0)).unwrap();
    delete_slot(&paths[2]).unwrap();

    assert_eq!(std::fs::read(&paths[0]).unwrap(), before[0]);
    assert_eq!(std::fs::read(&paths[3]).unwrap(), before[3]);
    assert_eq!(read_slot(&paths[2]), SlotFile::Empty);
    assert_eq!(
        read_slot(&paths[1]),
        SlotFile::Occupied(Box::new(world(10.0)))
    );
}

#[test]
fn selection_round_trips_and_defaults_to_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = SaveDir::new(dir.path(), "dev").selection_path();
    assert_eq!(read_selection(&path), Selection::default());

    let selection = Selection {
        character: 2,
        run: -1,
    };
    write_selection(&path, selection).unwrap();
    assert_eq!(read_selection(&path), selection);

    std::fs::write(&path, b"garbage").unwrap();
    assert_eq!(read_selection(&path), Selection::default());
}

// A character file written before attack modes existed has no `modes`: it
// reads, and each slot carries no mode, which composition then restores as the
// weapon's default with one warning per modal weapon.
#[test]
fn character_file_without_modes_reads_with_none_carried() {
    let record: LoadoutRecord = serde_json::from_value(serde_json::json!({
        "wieldables": ["pistol"],
        "magazines": [4],
    }))
    .unwrap();
    let mut warnings = Vec::new();
    let carried = record.to_carried(&mut warnings).unwrap();
    assert!(carried.modes.iter().all(Option::is_none));
    assert!(warnings.is_empty(), "{warnings:?}");
    let written = serde_json::to_value(LoadoutRecord::from_carried(Some(&carried))).unwrap();
    assert!(written.get("modes").is_none(), "no modes write no key");
}

fn run_with_maps() -> LedgerDocument {
    let lava = MapRecord {
        catalog_id: "lava".into(),
        emptied_points: vec![
            EmptiedPointRecord {
                item: "cash_stack".into(),
                position: [1.5, -0.25, 32.0],
                ..EmptiedPointRecord::default()
            },
            EmptiedPointRecord {
                item: "medkit".into(),
                position: [0.1, 0.2, 0.3],
                takers: vec![TakerRecord::Character([0xab; 16])],
                keep_taken: true,
            },
        ],
        dropped_weapons: vec![DroppedWeaponRecord {
            item: "rifle".into(),
            position: [4.0, 0.0, -1.0],
            facing: [0.0, 0.5, 0.0, 0.75],
            magazine: 7,
            mode: Some("burst".into()),
            dropper: Some(TakerRecord::Character([1; 16])),
        }],
    };
    LedgerDocument {
        maps: vec![lava],
        ..LedgerDocument::default()
    }
}

#[test]
fn run_file_round_trips_what_was_taken_and_dropped() {
    let run = run_with_maps();
    let bytes = run.to_vec().unwrap();
    assert_eq!(LedgerDocument::from_slice(&bytes).unwrap(), run);

    let file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let lava = &file["maps"][0];
    assert_eq!(lava["catalogId"], "lava");
    let taker = &lava["emptiedPoints"][1]["takers"][0]["character"];
    assert_eq!(*taker, "ab".repeat(16));
    // What says nothing is not written.
    let plain = lava["emptiedPoints"][0].as_object().unwrap();
    assert!(!plain.contains_key("takers") && !plain.contains_key("keepTaken"));
}

/// [`run_with_maps`], where players known by these seats alone took and dropped
/// things too.
fn run_with_seats(seats: [u16; 2]) -> LedgerDocument {
    let mut run = run_with_maps();
    let [first, second] = seats.map(|seat| TakerRecord::Seat(Seat(seat)));
    let lava = &mut run.maps[0];
    lava.emptied_points[1].takers.extend([first, second]);
    let their_own = EmptiedPointRecord {
        item: "medkit".into(),
        position: [9.0, 0.0, 0.0],
        takers: vec![first],
        keep_taken: true,
    };
    lava.emptied_points.push(their_own.clone());
    lava.dropped_weapons.push(DroppedWeaponRecord {
        item: "pistol".into(),
        dropper: Some(first),
        ..DroppedWeaponRecord::default()
    });
    run.maps.push(MapRecord {
        catalog_id: "ice".into(),
        emptied_points: vec![their_own],
        dropped_weapons: Vec::new(),
    });
    run
}

// A point whose only taker is left out must go whole: without takers its entry
// says that the item is gone for everyone.
#[test]
fn a_run_file_leaves_out_who_is_known_by_their_seat_alone() {
    let bytes = run_with_seats([1, 2]).to_vec().unwrap();
    assert_eq!(LedgerDocument::from_slice(&bytes).unwrap(), run_with_maps());
}

#[test]
fn forgetting_a_seat_leaves_every_other_taker_and_dropper() {
    let mut run = run_with_seats([1, 2]);
    forget_seat(&mut run.maps, Seat(2));
    let mut expected = run_with_seats([1, 2]);
    expected.maps[0].emptied_points[1].takers.pop();
    assert_eq!(run, expected);

    forget_seat(&mut run.maps, Seat(1));
    assert_eq!(run, run_with_maps(), "the map that had only theirs is gone");
}

// The character had taken from one of the points already, which counts once.
#[test]
fn what_a_seat_took_and_dropped_is_the_characters_it_turns_out_to_be() {
    let mut run = run_with_seats([1, 2]);
    for map in &mut run.maps {
        map.recognize_seat(Seat(1), [0xab; 16]);
    }
    let theirs = TakerRecord::Character([0xab; 16]);
    let mut expected = run_with_seats([1, 2]);
    let [lava, ice] = expected.maps.as_mut_slice() else {
        panic!("two maps");
    };
    lava.emptied_points[1].takers = vec![TakerRecord::Seat(Seat(2)), theirs];
    for point in [&mut lava.emptied_points[2], &mut ice.emptied_points[0]] {
        point.takers = vec![theirs];
    }
    lava.dropped_weapons[1].dropper = Some(theirs);
    assert_eq!(run, expected);
}

#[test]
fn a_run_file_without_maps_remembers_nothing_and_writes_none() {
    let before = LedgerDocument::from_slice(br#"{"version":1,"level":{"catalogId":"e1"}}"#);
    let before = before.unwrap();
    assert!(before.maps.is_empty());
    let text = String::from_utf8(before.to_vec().unwrap()).unwrap();
    assert!(!text.contains("maps"), "{text}");
}

// One entry a later build or a bad disk garbled must not cost the run.
#[test]
fn an_unreadable_taken_or_dropped_entry_is_dropped_alone() {
    let mut file: serde_json::Value =
        serde_json::from_slice(&run_with_maps().to_vec().unwrap()).unwrap();
    let lava = &mut file["maps"][0];
    lava["emptiedPoints"][0]["position"] = "nowhere".into();
    lava["emptiedPoints"][1]["takers"][0] = serde_json::json!({ "character": "not hex" });
    let good = lava["droppedWeapons"][0].clone();
    lava["droppedWeapons"] = serde_json::json!([{ "item": 3 }, good]);
    file["maps"]
        .as_array_mut()
        .unwrap()
        .push("not a map".into());

    let read = LedgerDocument::from_slice(&serde_json::to_vec(&file).unwrap()).unwrap();
    assert_eq!(read.maps.len(), 1);
    assert!(read.maps[0].emptied_points.is_empty());
    assert_eq!(
        read.maps[0].dropped_weapons,
        run_with_maps().maps[0].dropped_weapons
    );
}
