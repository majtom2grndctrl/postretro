use postretro_combat_model::{EnvironmentTuning, TuningPayload, WieldableTuningPayload};
use postretro_entities::data_descriptors::QuickMeleeChoice;
use postretro_entities::{EntityTypeDescriptor, InventoryDescriptor};
use postretro_foundation::{
    ActivationTrigger, AmmoResource, BoolOrIr, CrouchParams, DashParams, HeatResource, NumberOrIr,
    PlayerMovementDescriptor, ResolutionMode, WeaponActivationDescriptor, WeaponDescriptor,
};
use postretro_scripting_core::runtime::{ModInputBinding, ModInputBlock, ModInputCommand};
use postretro_test_log_capture::LogCapture;

use super::{joined_facts, registry_facts, tuning_facts};
use crate::input::{
    BindingSources, BindingState, Command, DeviceClass, InputSystem, default_bindings,
};

#[path = "bindings_tests/trade_wieldable_tests.rs"]
mod trade_wieldable_tests;

fn dash() -> DashParams {
    DashParams {
        boost_speed: NumberOrIr::Literal(12.0),
        momentum_retention: NumberOrIr::Literal(0.5),
        steer_control: NumberOrIr::Literal(0.3),
        dash_drag: NumberOrIr::Literal(2.0),
        cooldown_ms: NumberOrIr::Literal(400.0),
        air_dashes: 1,
        preserve_vertical: BoolOrIr::Literal(false),
    }
}

fn movement(with_dash: bool, with_crouch: bool) -> PlayerMovementDescriptor {
    let mut movement = crate::mod_digest::tests::movement_descriptor();
    movement.dash = with_dash.then(dash);
    movement.crouch = with_crouch.then_some(CrouchParams {
        half_height: 0.5,
        eye_height: 0.3,
        transition_rate: 8.0,
    });
    movement
}

fn entity(name: &str) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(name.to_string()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: None,
        weapon_speed: None,
        touchable: None,
        mesh: None,
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

fn weapon(
    ammo: Option<AmmoResource>,
    heat: Option<HeatResource>,
    secondary: bool,
) -> WeaponDescriptor {
    let mut value = serde_json::json!({
        "damage": 10, "range": 100, "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 300,
            "steps": [{ "kind": "shot" }] },
    });
    if secondary {
        value["secondary"] = value["primary"].clone();
    }
    let mut descriptor: WeaponDescriptor =
        serde_json::from_value(value).expect("minimal weapon descriptor parses");
    descriptor.ammo = ammo;
    descriptor.heat = heat;
    descriptor
}

fn magazine() -> AmmoResource {
    serde_json::from_value(serde_json::json!({
        "resource": { "kind": "resource", "name": "rounds" },
        "magazine": 6,
        "reserve": 0,
    }))
    .expect("ammo resource parses")
}

fn heat() -> HeatResource {
    serde_json::from_value(serde_json::json!({
        "perShot": 0.1, "overheatAt": 1.0, "coolPerSecond": 0.5
    }))
    .expect("heat resource parses")
}

#[test]
fn dash_is_relevant_when_any_of_two_movement_descriptors_has_it() {
    let mut without = entity("walker");
    without.movement = Some(movement(false, false));
    assert!(!registry_facts(&[without.clone()]).dash);
    let mut with = entity("dasher");
    with.movement = Some(movement(true, false));
    assert!(registry_facts(&[without, with]).dash);
}

#[test]
fn reload_crouch_and_alt_fire_follow_their_descriptors() {
    let mut crouching = entity("player");
    crouching.movement = Some(movement(false, true));
    let facts = registry_facts(&[crouching]);
    assert!(facts.crouch && !facts.magazine && !facts.secondary);

    let mut rifle = entity("rifle");
    rifle.weapon = Some(weapon(Some(magazine()), None, false));
    let facts = registry_facts(&[rifle]);
    assert!(facts.magazine && !facts.secondary && !facts.crouch);

    let mut beam = entity("beam");
    beam.weapon = Some(weapon(None, Some(heat()), true));
    let facts = registry_facts(&[beam]);
    assert!(!facts.magazine && facts.secondary);
}

#[test]
fn a_one_weapon_magazine_or_secondary_survives_a_second_weapon_without() {
    let mut rifle = entity("rifle");
    rifle.weapon = Some(weapon(Some(magazine()), None, true));
    let mut knife = entity("knife");
    knife.weapon = Some(weapon(None, None, false));
    let facts = registry_facts(&[rifle, knife]);
    assert!(facts.magazine && facts.secondary);
}

fn tuning_with_dash() -> TuningPayload {
    TuningPayload::new(
        Some(movement(true, false)),
        TuningPayload::empty_wieldables(),
        EnvironmentTuning {
            level_gravity: -9.81,
            fluids: Default::default(),
            status_names: Vec::new(),
        },
    )
}

#[test]
fn host_tuning_makes_dash_relevant_for_a_client_registry_without_it() {
    let local = registry_facts(&[]);
    assert!(!local.dash);
    assert!(local.union(tuning_facts(&tuning_with_dash())).dash);
}

fn rifle_row() -> WieldableTuningPayload {
    WieldableTuningPayload {
        canonical_name: "rifle".to_string(),
        placement: postretro_foundation::LEGACY_WEAPON_PLACEMENT,
        quick_melee: Default::default(),
        muzzle_offset: None,
        range: 64.0,
        primary: WeaponActivationDescriptor::single(ActivationTrigger::Press, 100.0),
        secondary: Some(WeaponActivationDescriptor::single(
            ActivationTrigger::Press,
            100.0,
        )),
        damage: 10.0,
        knockback: None,
        projectile: None,
        splash: None,
        ammo: Some(magazine()),
        heat: None,
        pellet_count: 1,
        spread_degrees: 0.0,
        bloom_per_shot_degrees: 0.0,
        bloom_max_degrees: 0.0,
        bloom_decay_degrees_per_second: 0.0,
        bloom_decay_delay_ms: 0.0,
        movement_spread_degrees: 0.0,
        spread_vertical_bias: 0.0,
        resolution: ResolutionMode::Hitscan,
        lower_ms: 0,
        raise_ms: 0,
        block_during_reload: None,
        secondary_route: None,
        modes: Vec::new(),
        mode_numbers: Vec::new(),
        default_mode: None,
        mode_switch_ms: 0,
        instance: 0,
        applied_mode: 0,
    }
}

fn environment() -> EnvironmentTuning {
    EnvironmentTuning {
        level_gravity: -9.81,
        fluids: Default::default(),
        status_names: Vec::new(),
    }
}

#[test]
fn host_tuning_wieldables_carry_magazine_and_secondary() {
    let mut slots = TuningPayload::empty_wieldables();
    let rifle = rifle_row();
    slots[0] = Some(rifle);
    let facts = tuning_facts(&TuningPayload::new(
        None,
        slots,
        EnvironmentTuning {
            level_gravity: -9.81,
            fluids: Default::default(),
            status_names: Vec::new(),
        },
    ));
    assert!(facts.magazine && facts.secondary && !facts.dash);
}

#[test]
fn dash_binds_while_host_tuning_is_installed_and_unbinds_after_demote() {
    // P5: the table rebuilds when tuning clears, not only when it installs.
    let mut state = BindingState::default();
    let mut input = InputSystem::new(default_bindings());
    let local = registry_facts(&[]);
    let solo = BindingSources {
        entity_types_generation: 1,
        tuning: None,
    };
    state.rebuild(solo, local, &mut input);
    let dash_bound = |state: &BindingState| {
        !state
            .table()
            .inputs(Command::Dash, DeviceClass::KeyboardMouse)
            .is_empty()
    };
    assert!(!dash_bound(&state));

    let participating = BindingSources {
        entity_types_generation: 1,
        tuning: Some(7),
    };
    assert!(state.needs_rebuild(participating));
    state.rebuild(
        participating,
        local.union(tuning_facts(&tuning_with_dash())),
        &mut input,
    );
    assert!(dash_bound(&state));

    // A demote clears tuning without bumping its generation.
    assert!(state.needs_rebuild(solo));
    state.rebuild(solo, local, &mut input);
    assert!(!dash_bound(&state));
}

#[test]
fn the_controls_panel_lists_dash_from_the_registry_before_any_level_loads() {
    // P6, R5: opening the panel from the frontend reads a table built from the
    // committed registry, with no level loaded.
    for with_dash in [true, false] {
        let mut app = crate::app::controls_panel::tests::test_app();
        let mut pawn = entity("pawn");
        pawn.movement = Some(movement(with_dash, false));
        app.session
            .as_ref()
            .unwrap()
            .scripting
            .script_ctx
            .data_registry
            .borrow_mut()
            .replace_entity_types(vec![pawn]);
        app.open_controls_panel();
        let session = app.session.as_ref().unwrap();
        let rows = crate::app::controls_panel::controls_rows(
            session.bindings.table(),
            session.bindings.author(),
        );
        assert_eq!(
            rows.iter().any(|row| row.command == Command::Dash),
            with_dash
        );
    }
}

// --- `assist` relevance (E18 revive-assist AC7, AC8) ---

fn life_states(assistable: bool) -> postretro_entities::data_descriptors::LifeStatesDescriptor {
    use postretro_foundation::{Assistable, LifeStateProfile};
    postretro_entities::data_descriptors::LifeStatesDescriptor {
        initial: "alive".into(),
        states: [
            ("alive".to_string(), LifeStateProfile::default()),
            (
                "down".to_string(),
                LifeStateProfile {
                    assistable: assistable.then(Assistable::default),
                    ..LifeStateProfile::default()
                },
            ),
        ]
        .into_iter()
        .collect(),
        rejoin: Default::default(),
        npc_states: Default::default(),
        state_ids: Default::default(),
        table_revision: 0,
    }
}

#[test]
fn assist_is_relevant_exactly_when_a_loaded_life_state_declares_assistable() {
    let mut plain = entity("plain");
    plain.life_states = Some(life_states(false));
    assert!(!registry_facts(&[plain.clone(), entity("none")]).assistable);
    let mut reviver = entity("reviver");
    reviver.life_states = Some(life_states(true));
    assert!(registry_facts(&[plain, reviver]).assistable);
}

#[test]
fn host_tuning_life_state_profiles_make_assist_relevant_in_co_op() {
    let mut tuning = tuning_with_dash();
    assert!(!tuning_facts(&tuning).assistable);
    tuning.life_state_profiles = vec![(
        1,
        postretro_foundation::LifeStateProfile {
            assistable: Some(Default::default()),
            ..Default::default()
        },
    )];
    let facts = tuning_facts(&tuning);
    assert!(facts.assistable && facts.dash, "the other facts survive");
    assert!(registry_facts(&[]).union(facts).assistable);
}

/// Install `pawn` as the mod's only entity type in a fresh session and run the
/// Input stage's refresh, as the first gameplay frame does before it reads a
/// snapshot.
fn session_after_first_refresh(pawn: EntityTypeDescriptor) -> crate::App {
    let mut app = crate::app::controls_panel::tests::test_app();
    app.session
        .as_ref()
        .unwrap()
        .scripting
        .script_ctx
        .data_registry
        .borrow_mut()
        .replace_entity_types(vec![pawn]);
    app.refresh_effective_bindings();
    app
}

#[test]
fn irrelevant_assist_session_first_gameplay_frame_fires_use_on_press() {
    use crate::input::{Action, ButtonState};
    use winit::keyboard::KeyCode;
    // The boot seed is relevance-blind: on it, Use on E would wait for a
    // release beside the engine `hold`. The refresh replaces it first.
    let mut boot = InputSystem::new(default_bindings());
    boot.handle_keyboard_event_at(KeyCode::KeyE, true, 0.0);
    assert_eq!(
        boot.snapshot_at(0.01).button(Action::Use),
        ButtonState::Inactive
    );

    let mut pawn = entity("pawn");
    pawn.life_states = Some(life_states(false));
    let mut app = session_after_first_refresh(pawn);
    let session = app.session.as_mut().unwrap();
    let rows = crate::app::controls_panel::controls_rows(
        session.bindings.table(),
        session.bindings.author(),
    );
    assert!(rows.iter().all(|row| row.command != Command::Assist));
    let input = &mut session.input_system;
    let t = input.now();
    input.handle_keyboard_event_at(KeyCode::KeyE, true, t);
    let snapshot = input.snapshot_at(t + 0.01);
    assert_eq!(snapshot.button(Action::Use), ButtonState::Pressed);
    assert!(!snapshot.button(Action::Assist).is_active());
}

#[test]
fn relevant_assist_session_lists_assist_and_holds_it_on_key_e() {
    use crate::input::{Action, ButtonState};
    use winit::keyboard::KeyCode;
    let mut pawn = entity("pawn");
    pawn.life_states = Some(life_states(true));
    let mut app = session_after_first_refresh(pawn);
    let session = app.session.as_mut().unwrap();
    let rows = crate::app::controls_panel::controls_rows(
        session.bindings.table(),
        session.bindings.author(),
    );
    assert!(rows.iter().any(|row| row.command == Command::Assist));
    let input = &mut session.input_system;
    let t = input.now();
    input.handle_keyboard_event_at(KeyCode::KeyE, true, t);
    let pending = input.snapshot_at(t + 0.01);
    assert_eq!(pending.button(Action::Use), ButtonState::Inactive);
    let held = input.snapshot_at(t + 0.3);
    assert!(held.button(Action::Assist).is_active());
    assert_eq!(held.button(Action::Use), ButtonState::Inactive);
}

// I9: on a client the host's modal row decides the selector commands and
// alt-fire, as local content's would; a client holding no modes locally still
// binds them once the host's tuning lists modes.
#[test]
fn mode_relevance_follows_host_tuning() {
    let mut modal = rifle_row();
    modal.secondary = None;
    modal.ammo = None;
    let plain = tuning_facts(&TuningPayload::new(
        None,
        Box::new(std::array::from_fn(|slot| {
            (slot == 0).then(|| modal.clone())
        })),
        environment(),
    ));
    assert_eq!(plain.attack_modes, 0);
    assert!(
        !plain.secondary,
        "a row with no modes and no secondary leaves alt-fire unbound"
    );

    modal.secondary_route = Some(postretro_foundation::AttackModeRoute::Cycle);
    modal.modes = vec![
        serde_json::from_value(serde_json::json!({ "name": "semi" })).unwrap(),
        serde_json::from_value(serde_json::json!({ "name": "burst" })).unwrap(),
        serde_json::from_value(serde_json::json!({ "name": "auto" })).unwrap(),
    ];
    modal.mode_numbers = vec![1, 2, 3];
    modal.default_mode = Some("semi".to_string());
    let facts = tuning_facts(&TuningPayload::new(
        None,
        Box::new(std::array::from_fn(|slot| {
            (slot == 0).then(|| modal.clone())
        })),
        environment(),
    ));
    assert_eq!(facts.attack_modes, 3);
    assert!(
        facts.secondary,
        "a cycle route over two or more modes binds alt-fire"
    );
}

// --- `quick_melee` relevance and the load warning ---

fn player_with(quick_melee: QuickMeleeChoice) -> EntityTypeDescriptor {
    let mut player = entity("player");
    player.inventory = Some(InventoryDescriptor {
        loadout: Vec::new(),
        quick_melee,
        slots: None,
        when_full: Default::default(),
    });
    player
}

fn weapon_with(quick_melee: QuickMeleeChoice) -> EntityTypeDescriptor {
    let mut rifle = entity("rifle");
    rifle.weapon = Some(postretro_foundation::WeaponDescriptor {
        quick_melee,
        ..postretro_foundation::fists_weapon()
    });
    rifle
}

fn knife() -> QuickMeleeChoice {
    QuickMeleeChoice::Weapon("knife".to_string())
}

#[test]
fn quick_melee_is_relevant_if_a_player_has_one_or_any_weapon_names_one() {
    use QuickMeleeChoice::{Off, Omitted};
    for (player, weapon, relevant) in [
        (player_with(Omitted), Omitted, true),
        (player_with(knife()), Off, true),
        (player_with(Off), Omitted, false),
        (player_with(Off), Off, false),
        (player_with(Off), knife(), true),
        (entity("player"), Omitted, false),
    ] {
        let facts = registry_facts(&[player, weapon_with(weapon.clone())]);
        assert_eq!(facts.quick_melee, relevant, "{weapon:?} in hand");
    }
}

#[test]
fn a_joined_clients_quick_melee_is_relevant_by_the_hosts_tuning_alone() {
    let row = WieldableTuningPayload {
        canonical_name: "knife".to_string(),
        ..rifle_row()
    };
    // Named by the pawn itself or by a gun it carries.
    let own = Some("knife".to_string());
    let named = tuning_facts(&tuning_with_dash().with_quick_melee(own, vec![row.clone()]));
    let by_a_gun = tuning_facts(&tuning_with_dash().with_quick_melee(None, vec![row]));
    let none = tuning_facts(&tuning_with_dash());
    for own in [QuickMeleeChoice::Omitted, QuickMeleeChoice::Off] {
        let local = registry_facts(&[player_with(own)]);
        assert!(joined_facts(local, named).quick_melee);
        assert!(joined_facts(local, by_a_gun).quick_melee);
        assert!(!joined_facts(local, none).quick_melee);
        assert!(joined_facts(local, none).dash, "the rest is the union");
    }
}

/// `players` registered, `input` loaded as the mod's block, and the table built.
fn loaded(players: Vec<EntityTypeDescriptor>, input: Option<&ModInputBlock>) -> crate::App {
    let mut app = crate::app::controls_panel::tests::test_app();
    let session = app.session.as_ref().unwrap();
    let registry = &session.scripting.script_ctx.data_registry;
    registry.borrow_mut().replace_entity_types(players);
    app.load_author_bindings(input);
    app.refresh_effective_bindings();
    app
}

/// A block whose one entry binds quick melee on V and leaves the pad unsaid.
fn melee_on_v() -> ModInputBlock {
    ModInputBlock {
        commands: vec![ModInputCommand {
            id: Command::QuickMelee.id().to_string(),
            position: 1,
            keyboard_mouse: Some(vec![ModInputBinding {
                input: "KeyV".to_string(),
                activator: None,
                threshold: None,
            }]),
            ..ModInputCommand::default()
        }],
        ..ModInputBlock::default()
    }
}

#[test]
fn only_a_mod_that_names_a_quick_melee_weapon_hears_that_a_class_has_no_input() {
    use QuickMeleeChoice::{Off, Omitted};
    let block = melee_on_v();
    for (choice, gun, input, warned) in [
        (knife(), Omitted, None, vec!["keyboardMouse", "gamepad"]),
        (knife(), Omitted, Some(&block), vec!["gamepad"]),
        (Omitted, knife(), None, vec!["keyboardMouse", "gamepad"]),
        (Omitted, Omitted, None, vec![]),
        (Off, Omitted, None, vec![]),
    ] {
        let capture = LogCapture::start();
        let entities = vec![player_with(choice.clone()), weapon_with(gun.clone())];
        loaded(entities, input);
        let records = capture.records();
        let warnings: Vec<_> = records
            .iter()
            .filter(|record| record.level <= log::Level::Warn)
            .map(|record| record.message.as_str())
            .collect();
        assert_eq!(
            warnings.len(),
            warned.len(),
            "{choice:?}, {gun:?}: {warnings:?}"
        );
        for (warning, class) in warnings.iter().zip(warned) {
            for part in ["input block", "`quick_melee`", class, "`quickMelee`"] {
                assert!(warning.contains(part), "lacks {part}: {warning}");
            }
        }
    }
}

#[test]
fn a_player_with_quick_melee_off_has_it_neither_bound_nor_listed() {
    let block = melee_on_v();
    for (choice, relevant) in [
        (QuickMeleeChoice::Omitted, true),
        (QuickMeleeChoice::Off, false),
    ] {
        let app = loaded(vec![player_with(choice)], Some(&block));
        let bindings = &app.session.as_ref().unwrap().bindings;
        let bound = bindings
            .table()
            .inputs(Command::QuickMelee, DeviceClass::KeyboardMouse);
        assert_eq!(!bound.is_empty(), relevant);
        let rows = crate::app::controls_panel::controls_rows(bindings.table(), bindings.author());
        let listed = rows.iter().any(|row| row.command == Command::QuickMelee);
        assert_eq!(listed, relevant);
    }
}
