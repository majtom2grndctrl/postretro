// Manual measurement: what melee adds to a player's tuning payload: a weapon
// slot's row, and a quick weapon's row. It asserts only the round trip, and
// prints.
// See: context/lib/networking.md · context/lib/testing_guide.md §3 (Resource bounds)
//
// Sizes, not times, so any profile and any machine gives the same figures:
//   cargo test --release -p postretro-netcode --lib melee_payload_bytes_row -- --ignored --nocapture --test-threads=1
//
// The weapons copy the dev mod's `dev_blade`, `dev_hammer`, `dev_fists` and
// `dev_punch` (content/dev/scripts), timed by the `hit` spans of their view clips as a host
// times them. The payload carries no clip, sound or damage type, so none is here.

use std::cell::Cell;
use std::rc::Rc;

use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::{DescriptorProvenance, DescriptorSpawnPath};
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{StrikeClip, StrikeTimings, WeaponDescriptor};
use postretro_net::wire::{self, ServerControlMessage};
use serde_json::{Value, json};

use super::clips::descriptor;
use super::*;

/// renet 2.0.1's `packet::SLICE_SIZE`: a longer message takes one packet for
/// each slice of it.
const RENET_SLICE_BYTES: usize = 1_200;

/// A view clip's name, and its length and `hit` span in seconds.
type Clip = (&'static str, f32, Option<(f32, f32)>);

const CLIPS: [Clip; 12] = [
    ("slash", 0.4, Some((0.12, 0.2))),
    ("backslash", 0.4, Some((0.12, 0.2))),
    ("overhead", 0.6, Some((0.25, 0.33))),
    ("thrust", 0.32, Some((0.08, 0.14))),
    ("rising", 0.42, Some((0.11, 0.19))),
    ("slam", 0.8, Some((0.34, 0.43))),
    ("sweep", 0.7, None),
    ("crush", 0.76, Some((0.17, 0.27))),
    ("jab", 0.3, Some((0.09, 0.14))),
    ("cross", 0.42, Some((0.16, 0.23))),
    ("haymaker", 0.46, Some((0.11, 0.19))),
    ("punch", 0.36, Some((0.11, 0.17))),
];

/// A strike on the clip of its own name, with `more` of its fields.
fn strike(name: &str, arc: u32, more: Value) -> Value {
    let mut strike =
        json!({ "kind": "strike", "name": name, "arc": arc, "view": { "clip": name } });
    let more = more.as_object().expect("an object of fields").clone();
    strike.as_object_mut().unwrap().extend(more);
    strike
}

fn press(recovery_ms: u32, steps: Vec<Value>) -> Value {
    json!({ "trigger": "press", "recoveryMs": recovery_ms, "steps": steps })
}

/// What every dev melee weapon shares, under `more`.
fn weapon(more: Value) -> WeaponDescriptor {
    let mut weapon = json!({
        "resolution": "melee",
        "viewmodel": "models/view.gltf",
        "placement": { "positionFromCenter": { "right": 0.25, "up": -0.3, "forward": 0.5 } },
    });
    let more = more.as_object().expect("an object of fields").clone();
    weapon.as_object_mut().unwrap().extend(more);
    let mut weapon: WeaponDescriptor = serde_json::from_value(weapon).expect("a melee weapon");
    for (index, mode) in weapon.modes.iter_mut().enumerate() {
        mode.number = index as u32 + 1;
    }
    weapon.validate().expect("the weapon validates")
}

fn dev_blade() -> WeaponDescriptor {
    let chain = || json!({ "chain": { "startMs": 260, "endMs": 650 } });
    let slash = strike("slash", 120, chain());
    let backslash = strike("backslash", 120, chain());
    let overhead = strike(
        "overhead",
        50,
        json!({
            "reach": 2.6, "damage": 55,
            "knockback": { "speed": 9, "direction": { "forward": 1, "up": 0.6 } },
        }),
    );
    let thrust = || {
        strike(
            "thrust",
            25,
            json!({
                "reach": 3, "damage": 18, "knockback": { "speed": 1 },
                "chain": { "startMs": 180, "endMs": 480 },
            }),
        )
    };
    let rising = strike(
        "rising",
        60,
        json!({
            "damage": 35,
            "knockback": { "speed": 8, "direction": { "forward": 0.3, "up": 1 } },
        }),
    );
    weapon(json!({
        "damage": 30, "range": 2.2, "knockback": { "speed": 3 },
        "primary": press(700, vec![slash, backslash, overhead]),
        "secondaryRoute": { "route": "cycle" },
        "modes": [
            { "name": "highStance", "label": "HIGH" },
            {
                "name": "lowStance", "label": "LOW",
                "primary": press(420, vec![thrust(), thrust(), rising]),
            },
        ],
        "defaultMode": "highStance",
        "modeSwitchMs": 200,
    }))
}

/// `activation.charge.times(slope).plus(floor)`, for a strike's damage and speed.
fn by_charge(slope: f32, floor: f32) -> Value {
    let scale = || {
        json!({
            "op": "add",
            "a": { "op": "mul", "a": { "op": "input", "name": "charge" },
                   "b": { "op": "const", "value": slope } },
            "b": { "op": "const", "value": floor },
        })
    };
    json!({ "damage": scale(), "knockbackSpeed": scale() })
}

fn charged(recovery_ms: u32, charge: Value, step: Value) -> Value {
    let mut activation = press(recovery_ms, vec![step]);
    activation["charge"] = charge;
    activation
}

fn dev_hammer() -> WeaponDescriptor {
    let slam = strike(
        "slam",
        60,
        json!({
            "damage": 90,
            "knockback": { "speed": 11, "direction": { "forward": 1, "up": 0.8 } },
            "chain": { "startMs": 560, "endMs": 1100 },
        }),
    );
    let sweep = strike(
        "sweep",
        170,
        json!({ "damage": 50, "swingMs": 700, "window": { "startMs": 220, "endMs": 400 } }),
    );
    let crush = strike(
        "crush",
        80,
        json!({
            "reach": 2.8, "damage": 160,
            "knockback": { "speed": 18, "direction": { "forward": 1, "up": 1 } },
            "scale": by_charge(0.75, 0.25),
        }),
    );
    weapon(json!({
        "damage": 50, "range": 2.6, "knockback": { "speed": 6 },
        "primary": press(1100, vec![slam, sweep]),
        "secondary": charged(1200, json!({ "minMs": 250, "fullMs": 900 }), crush),
    }))
}

fn dev_fists() -> WeaponDescriptor {
    let jab = strike(
        "jab",
        90,
        json!({ "chain": { "startMs": 180, "endMs": 500 } }),
    );
    let cross = strike(
        "cross",
        90,
        json!({ "damage": 25, "knockback": { "speed": 5 } }),
    );
    let haymaker = strike(
        "haymaker",
        110,
        json!({
            "damage": 75,
            "knockback": { "speed": 12, "direction": { "forward": 1, "up": 0.4 } },
            "scale": by_charge(0.67, 0.33),
        }),
    );
    weapon(json!({
        "damage": 15, "range": 2, "knockback": { "speed": 2 }, "quickMelee": false,
        "primary": press(450, vec![jab, cross]),
        "secondary": charged(600, json!({ "minMs": 150, "fullMs": 700 }), haymaker),
    }))
}

fn dev_punch() -> WeaponDescriptor {
    let punch = strike("punch", 90, json!({}));
    weapon(json!({
        "damage": 20, "range": 2, "knockback": { "speed": 4 },
        "primary": press(500, vec![punch]),
    }))
}

/// A host whose content is a player and `weapons`, timed from [`CLIPS`].
struct Host {
    registry: EntityRegistry,
    descriptors: Vec<EntityTypeDescriptor>,
}

impl Host {
    fn new(weapons: Vec<(&str, WeaponDescriptor)>) -> Self {
        let mut player = descriptor("player");
        player.movement = Some(movement_descriptor());
        let mut descriptors = vec![player];
        let mut timings = StrikeTimings::default();
        for (name, weapon) in weapons {
            timings.add_weapon(name, &weapon, &|clip| {
                CLIPS
                    .iter()
                    .find(|(name, ..)| *name == clip)
                    .map(|&(_, length, hit)| StrikeClip::from_seconds(length, hit))
            });
            let mut held = descriptor(name);
            held.weapon = Some(weapon);
            descriptors.push(held);
        }
        let mut registry = EntityRegistry::new();
        registry.set_strike_timings(timings, Rc::new(Cell::new(true)));
        Self {
            registry,
            descriptors,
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

    fn weapon(&mut self, name: &str) -> EntityId {
        let descriptor = self
            .descriptors
            .iter()
            .find(|descriptor| descriptor.canonical_name.as_deref() == Some(name))
            .and_then(|descriptor| descriptor.weapon.clone())
            .expect("the host lists the weapon");
        let id = self.spawn(name);
        let weapon = WeaponComponent::from_descriptor_with_canonical(&descriptor, Some(name));
        self.registry.set_component(id, weapon).unwrap();
        id
    }

    /// The payload of a player holding `slots`, with `quick` as its quick melee.
    fn payload(&mut self, slots: &[&str], quick: Option<&str>) -> TuningPayload {
        let pawn = self.spawn("player");
        let mut inventory = Inventory::default();
        for (slot, name) in slots.iter().enumerate() {
            inventory.wieldables[slot] = Some(self.weapon(name));
        }
        inventory.own_quick_melee = quick.map(|name| self.weapon(name));
        self.registry.set_component(pawn, inventory).unwrap();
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

/// The bytes of `payload` as the host encodes it and as its control message.
fn sizes(payload: &TuningPayload) -> (usize, usize) {
    let encoded = encode_tuning_payload(payload);
    let received = decode_tuning_payload(&encoded).expect("the client accepts it");
    assert_eq!(encode_tuning_payload(&received), encoded, "a round trip");
    let message = wire::encode(&ServerControlMessage::Tuning(encoded.clone()));
    (encoded.len(), message.len())
}

#[test]
#[ignore = "manual measurement; prints a melee row's and a quick weapon's payload bytes"]
fn melee_payload_bytes_row() {
    let mut host = Host::new(vec![
        ("dev_blade", dev_blade()),
        ("dev_hammer", dev_hammer()),
        ("dev_fists", dev_fists()),
        ("dev_punch", dev_punch()),
        ("fists", postretro_foundation::fists_weapon()),
    ]);
    println!(
        "[Melee] tuning payload: canonical JSON of one player's whole TuningPayload, and the \
         ServerControlMessage::Tuning that carries it on Channel::Control"
    );
    println!("[Melee] limit: {RENET_SLICE_BYTES} B a packet; a longer message is sliced");
    let (bare, _) = sizes(&host.payload(&[], None));
    let cases: [(&str, &[&str], Option<&str>); 7] = [
        ("no weapon, no quick melee", &[], None),
        ("dev_blade in a slot", &["dev_blade"], None),
        ("dev_hammer in a slot", &["dev_hammer"], None),
        ("dev_fists in a slot", &["dev_fists"], None),
        ("engine fists as quick melee", &[], Some("fists")),
        ("dev_punch as quick melee", &[], Some("dev_punch")),
        (
            "blade, hammer, quick dev_punch",
            &["dev_blade", "dev_hammer"],
            Some("dev_punch"),
        ),
    ];
    for (label, slots, quick) in cases {
        let payload = host.payload(slots, quick);
        assert_eq!(payload.wieldables.iter().flatten().count(), slots.len());
        assert_eq!(payload.quick_melee.is_some(), quick.is_some());
        let (json, message) = sizes(&payload);
        println!(
            "[Melee] {label:<31} | {json:>5} B JSON (+{:>4}) | {message:>5} B message | {} packet(s)",
            json - bare,
            message.div_ceil(RENET_SLICE_BYTES),
        );
    }
}
