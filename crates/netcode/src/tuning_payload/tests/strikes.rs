// Tests: a melee weapon's row carries the strike timing the host resolved, and
// each player's payload its own attack speed.
// See: context/lib/entity_model.md §Components (Weapon activations)

use super::clips::descriptor;
use super::*;
use postretro_entities::components::inventory::{HandQuickMelee, Inventory};
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{
    ActivationStepDescriptor, QuickMeleeChoice, StrikeClip, StrikeDescriptor, StrikeSpanMs,
    StrikeTimings, WeaponActivationDescriptor, WeaponDescriptor,
};

fn strike(name: &str, timing: serde_json::Value) -> serde_json::Value {
    let mut strike = serde_json::json!({ "kind": "strike", "name": name, "arc": 90.0 });
    let timing = timing.as_object().unwrap().clone();
    strike.as_object_mut().unwrap().extend(timing);
    strike
}

/// A blade with a combo that authors its timing, a second action and a mode's
/// action that author none.
fn blade() -> WeaponDescriptor {
    let action = |steps: Vec<serde_json::Value>| serde_json::json!({ "trigger": "press", "recoveryMs": 500, "steps": steps });
    let mut blade: WeaponDescriptor = serde_json::from_value(serde_json::json!({
        "damage": 10.0, "range": 2.0, "resolution": "melee",
        "clips": {
            "view": { "reload": { "clip": "blade_hone", "crossfadeMs": 40.0 } },
            "body": { "reload": { "state": "body_hone" } },
        },
        "primary": action(vec![
            strike("slash", serde_json::json!({
                "swingMs": 400,
                "window": { "startMs": 100, "endMs": 200 },
                "chain": { "startMs": 260, "endMs": 650 },
            })),
            strike("backslash", serde_json::json!({
                "window": { "startMs": 80, "endMs": 160 },
            })),
        ]),
        "secondary": action(vec![strike("poke", serde_json::json!({}))]),
        "modes": [{ "name": "wide", "primary": action(vec![strike("sweep", serde_json::json!({}))]) }],
    }))
    .unwrap();
    // The host's interned number for the mode.
    blade.modes[0].number = 3;
    blade.validate().expect("the blade validates")
}

fn strikes(action: &WeaponActivationDescriptor) -> impl Iterator<Item = &StrikeDescriptor> {
    action.steps.iter().map(|step| match step {
        ActivationStepDescriptor::Strike(strike) => &**strike,
        step => panic!("a blade only strikes: {step:?}"),
    })
}

/// Each strike of the weapon's own actions, then of its modes', with the length
/// and window it states.
type Timed<'a> = Vec<(&'a str, Option<u32>, Option<(u32, u32)>)>;

fn timed<'a>(
    primary: &'a WeaponActivationDescriptor,
    secondary: Option<&'a WeaponActivationDescriptor>,
    modes: &'a [postretro_foundation::AttackModeDescriptor],
) -> Timed<'a> {
    let own = std::iter::once(primary).chain(secondary);
    let modes = modes
        .iter()
        .flat_map(|mode| mode.primary.iter().chain(&mode.secondary));
    own.chain(modes)
        .flat_map(strikes)
        .map(|strike| {
            let window = strike.window.map(|span| (span.start_ms, span.end_ms));
            (strike.name.as_str(), strike.swing_ms, window)
        })
        .collect()
}

fn row_timing(payload: &TuningPayload) -> Timed<'_> {
    let row = payload.wieldables[0].as_ref().expect("the blade has a row");
    timed(&row.primary, row.secondary.as_ref(), &row.modes)
}

struct Host {
    registry: EntityRegistry,
    descriptors: Vec<EntityTypeDescriptor>,
}

impl Host {
    fn new() -> Self {
        let mut player = descriptor("player");
        player.movement = Some(movement_descriptor());
        let mut held = descriptor("blade");
        held.weapon = Some(blade());
        Self {
            registry: EntityRegistry::new(),
            descriptors: vec![player, held],
        }
    }

    fn spawn(&mut self, name: &str) -> EntityId {
        let id = self.registry.spawn(Transform::default());
        let provenance = DescriptorProvenance {
            canonical_name: name.to_string(),
            owned_components: Default::default(),
            map_overrides: Default::default(),
            spawn_path: DescriptorSpawnPath::DefaultWeapon,
        };
        self.registry.set_component(id, provenance).unwrap();
        id
    }

    /// A player holding a blade.
    fn player(&mut self) -> EntityId {
        let (pawn, held) = (self.spawn("player"), self.spawn("blade"));
        let weapon = WeaponComponent::from_descriptor_with_canonical(&blade(), Some("blade"));
        self.registry.set_component(held, weapon).unwrap();
        let mut inventory = Inventory::default();
        inventory.wieldables[0] = Some(held);
        self.registry.set_component(pawn, inventory).unwrap();
        pawn
    }

    fn attack_speed(&mut self, pawn: EntityId, attack: f32) {
        let speeds = WeaponSpeedComponent {
            descriptor: None,
            switch: 1.0,
            reload: 1.0,
            attack,
        };
        self.registry.set_component(pawn, speeds).unwrap();
    }

    fn payload(&self, pawn: EntityId) -> TuningPayload {
        crate::tuning_payload_for_pawn(
            &self.registry,
            pawn,
            &self.descriptors,
            None,
            &host_environment(),
            &[],
            0,
        )
    }
}

#[test]
fn a_melee_row_states_every_strikes_timing_and_names_no_clip() {
    let mut host = Host::new();
    let pawn = host.player();
    let encoded = encode_tuning_payload(&host.payload(pawn));
    let received = decode_tuning_payload(&encoded).unwrap();
    assert_eq!(encode_tuning_payload(&received), encoded, "a round trip");
    assert_eq!(
        row_timing(&received),
        [
            ("slash", Some(400), Some((100, 200))),
            ("backslash", Some(160), Some((80, 160))),
            ("poke", Some(0), Some((0, 0))),
            ("sweep", Some(0), Some((0, 0))),
        ]
    );
    let row = received.wieldables[0].as_ref().unwrap();
    assert_eq!(row.resolution, ResolutionMode::Melee);
    let chain = strikes(&row.primary).next().unwrap().chain.unwrap();
    assert_eq!((chain.start_ms, chain.end_ms), (260, 650));
    let json = String::from_utf8(encoded).unwrap();
    assert!(!json.contains("clip") && !json.contains("hone"), "{json}");
}

// A clip or a later edit can time a strike apart from what its weapon authors.
#[test]
fn the_payload_carries_the_timing_the_weapon_runs_on_over_the_one_it_authors() {
    let mut host = Host::new();
    let pawn = host.player();
    let mut resolved = blade();
    let wide = resolved.modes[0].primary.as_mut().unwrap();
    let actions = [
        &mut resolved.primary,
        resolved.secondary.as_mut().unwrap(),
        wide,
    ];
    let mut swing_ms = 300;
    for action in actions {
        for step in &mut action.steps {
            let ActivationStepDescriptor::Strike(strike) = step else {
                panic!("a blade only strikes");
            };
            strike.swing_ms = Some(swing_ms);
            strike.window = Some(StrikeSpanMs {
                start_ms: swing_ms / 10,
                end_ms: swing_ms / 5,
            });
            swing_ms += 100;
        }
    }
    let mut table = StrikeTimings::default();
    table.add_weapon("blade", &resolved, &|_| None);
    let authoritative = std::rc::Rc::new(std::cell::Cell::new(true));
    host.registry.set_strike_timings(table, authoritative);

    let sent = host.payload(pawn);
    let expected = [
        ("slash", Some(300), Some((30, 60))),
        ("backslash", Some(400), Some((40, 80))),
        ("poke", Some(500), Some((50, 100))),
        ("sweep", Some(600), Some((60, 120))),
    ];
    assert_eq!(row_timing(&sent), expected);
    let received = decode_tuning_payload(&encode_tuning_payload(&sent)).unwrap();
    // What the client installs, and compiles its programs from.
    let installed = received.wieldables[0].as_ref().unwrap().weapon_descriptor();
    assert_eq!(
        timed(
            &installed.primary,
            installed.secondary.as_ref(),
            &installed.modes
        ),
        expected
    );
}

// A clip's span may end after the chain its strike authors has opened. No load
// accepts that of authored numbers.
#[test]
fn a_window_that_outlasts_the_chains_opening_reaches_the_client_and_times_it_alike() {
    let mut host = Host::new();
    let pawn = host.player();
    let mut seen = blade();
    seen.viewmodel = Some("models/blade/view.gltf".to_string());
    let ActivationStepDescriptor::Strike(slash) = &mut seen.primary.steps[0] else {
        panic!("a blade only strikes");
    };
    slash.view = serde_json::from_value(serde_json::json!({ "clip": "long_cut" })).unwrap();
    // The chain is open from 260 ms to 650.
    for end in [0.5, 0.8] {
        let mut table = StrikeTimings::default();
        table.add_weapon("blade", &seen, &|clip| {
            (clip == "long_cut").then(|| StrikeClip::from_seconds(0.9, Some((0.1, end))))
        });
        let authoritative = std::rc::Rc::new(std::cell::Cell::new(true));
        host.registry.set_strike_timings(table, authoritative);
        let encoded = encode_tuning_payload(&host.payload(pawn));
        assert!(!String::from_utf8_lossy(&encoded).contains("long_cut"));
        let received = decode_tuning_payload(&encoded).expect("the row is accepted");
        let end_ms = (end * 1000.0) as u32;
        assert_eq!(
            row_timing(&received)[0],
            ("slash", Some(900), Some((100, end_ms)))
        );

        let installed = received.wieldables[0].as_ref().unwrap().weapon_descriptor();
        let client = WeaponComponent::from_descriptor_with_canonical(&installed, Some("blade"));
        let inventory = host.registry.get_component::<Inventory>(pawn).unwrap();
        let held = inventory.wieldables[0].unwrap();
        let hosts = host
            .registry
            .get_component::<WeaponComponent>(held)
            .unwrap();
        let ticks = [&client, hosts].map(|weapon| {
            let combo = weapon.activation_programs.primary.as_ref().unwrap();
            [500, 1000, 1183].map(|speed| combo.strikes[0].timing.ticks(speed, 60, true))
        });
        assert_eq!(ticks[0], ticks[1], "a span to {end} s");
        assert_eq!(ticks[0][1].chain.is_some(), end < 0.65);
    }
}

// Every wieldable slot stays as it is: the quick weapon has a row of its own.
#[test]
fn the_quick_melee_weapon_travels_in_its_own_row_with_the_timing_the_host_resolved() {
    let mut host = Host::new();
    let [owner, bare] = [(); 2].map(|()| host.player());
    let before = host.payload(owner);
    assert!(before.quick_melee.is_none(), "a pawn with no quick melee");
    let weapon = host.spawn("blade");
    let component = WeaponComponent::from_descriptor_with_canonical(&blade(), Some("blade"));
    host.registry.set_component(weapon, component).unwrap();
    let mut inventory = host
        .registry
        .get_component::<Inventory>(owner)
        .unwrap()
        .clone();
    inventory.own_quick_melee = Some(weapon);
    host.registry.set_component(owner, inventory).unwrap();

    let encoded = encode_tuning_payload(&host.payload(owner));
    let received = decode_tuning_payload(&encoded).unwrap();
    let before = decode_tuning_payload(&encode_tuning_payload(&before)).unwrap();
    assert_eq!(received.wieldables, before.wieldables);
    assert_eq!(received.quick_melee.as_deref(), Some("blade"));
    let [row] = &received.quick_weapons[..] else {
        panic!("one quick weapon: {:?}", received.quick_weapons);
    };
    assert_eq!(row.canonical_name, "blade");
    assert_eq!(row.instance, weapon.to_raw());
    assert_eq!(
        timed(&row.primary, row.secondary.as_ref(), &row.modes),
        row_timing(&received),
        "timed as the same weapon in a slot is"
    );
    let mut broken: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
    broken["quick_weapons"][0]["range"] = serde_json::json!(-1.0);
    let broken = decode_tuning_payload(&serde_json::to_vec(&broken).unwrap());
    assert!(matches!(broken, Err(TuningPayloadError::InvalidWeapon(_))));
    let json = String::from_utf8(encoded).unwrap();
    assert!(!json.contains("clip") && !json.contains("hone"), "{json}");
    assert!(
        host.payload(bare).quick_melee.is_none(),
        "the owner's alone"
    );
}

/// A payload of `host`'s for `pawn`, who holds a blade with `named`, if any, for quick
/// melee, or with quick melee off. Returns it with the named weapon.
fn payload_naming(
    host: &mut Host,
    pawn: EntityId,
    named: Option<EntityId>,
) -> Result<TuningPayload, TuningPayloadError> {
    let inventory = host.registry.get_component::<Inventory>(pawn);
    let mut inventory = inventory.unwrap().clone();
    let slot = inventory.wieldables.iter().position(Option::is_some);
    inventory.hand_quick_melee[slot.expect("fixture: a weapon in a slot")] =
        named.map_or(HandQuickMelee::Off, HandQuickMelee::Weapon);
    host.registry.set_component(pawn, inventory).unwrap();
    decode_tuning_payload(&encode_tuning_payload(&host.payload(pawn)))
}

#[test]
fn a_weapons_own_quick_melee_travels_by_name_and_a_change_of_it_is_a_change_of_tuning() {
    let mut host = Host::new();
    let owner = host.player();
    let before = host.payload(owner);
    let weapon = host.spawn("blade");
    let component = WeaponComponent::from_descriptor_with_canonical(&blade(), Some("blade"));
    host.registry.set_component(weapon, component).unwrap();

    let off = payload_naming(&mut host, owner, None).unwrap();
    let named = payload_naming(&mut host, owner, Some(weapon)).unwrap();
    let choice = |payload: &TuningPayload| {
        let row = payload.wieldables.iter().flatten().next();
        row.expect("the blade's row").quick_melee.clone()
    };
    assert_eq!(choice(&before), QuickMeleeChoice::Omitted);
    assert_eq!(choice(&off), QuickMeleeChoice::Off);
    assert_eq!(choice(&named), QuickMeleeChoice::Weapon("blade".into()));
    assert_eq!(off.quick_weapons, []);
    assert_eq!(named.quick_weapons.len(), 1);
    assert_eq!(named.quick_weapons[0].instance, weapon.to_raw());
    assert_eq!(named.quick_melee, None, "the pawn itself names none");
    assert!(!off.same_pawn_tuning(&before) && !named.same_pawn_tuning(&off));

    // A name with no row would leave the client swinging its own tuning of it.
    let mut orphan = named.clone();
    orphan.quick_weapons.clear();
    let mut twice = named;
    twice.quick_weapons.push(twice.quick_weapons[0].clone());
    for broken in [orphan, twice] {
        let refused = decode_tuning_payload(&encode_tuning_payload(&broken));
        assert!(matches!(
            refused,
            Err(TuningPayloadError::InvalidQuickMelee(_))
        ));
    }
}

#[test]
fn each_players_payload_carries_the_attack_speed_of_that_player() {
    let mut host = Host::new();
    let [owner, teammate, bare] = [(); 3].map(|()| host.player());
    host.attack_speed(owner, 2.0);
    host.attack_speed(teammate, 0.5);
    let speed = |host: &Host, pawn| {
        let received = decode_tuning_payload(&encode_tuning_payload(&host.payload(pawn)));
        received.unwrap().weapon_attack_speed
    };
    assert_eq!(speed(&host, owner), 2.0);
    assert_eq!(speed(&host, teammate), 0.5);
    assert_eq!(speed(&host, bare), 1.0);

    let before = host.payload(teammate);
    host.attack_speed(owner, 3.0);
    assert_eq!(speed(&host, owner), 3.0);
    assert_eq!(
        host.payload(teammate),
        before,
        "the owner's speed is its own"
    );
}
