// What a full inventory's tuning costs: bytes sent to the client that carries
// it, and the host's time to find what changed. `#[ignore]`d: run it on purpose with
//   cargo test --release -p postretro-netcode --lib -- --ignored --nocapture tuning_10
// See: context/lib/networking.md §What gates, and what replicates instead

use std::hint::black_box;
use std::time::{Duration, Instant};

use postretro_combat_model::TuningPayload;
use postretro_entities::EntityTypeDescriptor;
use postretro_entities::components::inventory::{HandQuickMelee, Inventory};
use postretro_entities::components::weapon_speed::WeaponSpeedComponent;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::registry::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{
    AmmoResource, KnockbackDescriptor, PlacementOffset, QuickMeleeChoice, ReloadStyle,
    WeaponPlacementDescriptor,
};

use crate::tuning_partial_update_tests::{
    empty_desc, env, provenance, spawn_weapon, unwrap_tuning_bytes, weapon_desc,
};
use crate::tuning_payload_for_pawn;
use crate::tuning_resend::{SentTuning, diff_live_for_test, tuning_control_if_changed};

const CLIENT: u64 = 1;
const TICKS_PER_SECOND: u32 = 60;

/// A gun with the values that a shipped one usually has.
fn gun(index: usize) -> EntityTypeDescriptor {
    let mut descriptor = weapon_desc(
        &format!("assault_rifle_{index}"),
        QuickMeleeChoice::Omitted,
        12.5,
    );
    let weapon = descriptor.weapon.as_mut().unwrap();
    weapon.spread_degrees = 1.25;
    weapon.bloom_per_shot_degrees = 0.35;
    weapon.bloom_max_degrees = 4.5;
    weapon.bloom_decay_degrees_per_second = 12.0;
    weapon.bloom_decay_delay_ms = 90.0;
    weapon.movement_spread_degrees = 1.75;
    weapon.lower_ms = 220;
    weapon.raise_ms = 280;
    weapon.knockback = Some(KnockbackDescriptor {
        speed: 1.5,
        upward_bias: 0.1,
        direction: None,
    });
    weapon.placement = Some(WeaponPlacementDescriptor {
        offset: PlacementOffset {
            right: 0.18,
            up: -0.16,
            forward: 0.42,
        },
        ..WeaponPlacementDescriptor::default()
    });
    weapon.ammo = Some(AmmoResource {
        resource: AmmoResource::resource_handle("bullets"),
        magazine: Some(30),
        cost_per_shot: 1,
        reserve: 90,
        reload_ms: Some(1_600),
        reload_style: Some(ReloadStyle::Magazine),
    });
    descriptor
}

struct Host {
    registry: EntityRegistry,
    pawn: EntityId,
    descriptors: Vec<EntityTypeDescriptor>,
}

impl Host {
    /// A player with `carried` guns and a slot for one more, if there can be one.
    fn carrying(carried: usize) -> Self {
        let mut registry = EntityRegistry::new();
        let pawn = registry.spawn(Transform::default());
        registry
            .set_component(pawn, provenance("player", DescriptorSpawnPath::NetworkSlot))
            .unwrap();
        registry.set_component(pawn, Inventory::default()).unwrap();
        let mut host = Self {
            registry,
            pawn,
            descriptors: vec![empty_desc("player")],
        };
        for slot in 0..carried {
            host.pick_up(slot);
        }
        host.switch_speed(1.0);
        host
    }

    fn pick_up(&mut self, slot: usize) {
        let gun = gun(slot);
        let weapon = spawn_weapon(&mut self.registry, &gun);
        self.descriptors.push(gun);
        let mut inventory = self
            .registry
            .get_component::<Inventory>(self.pawn)
            .unwrap()
            .clone();
        inventory.max_slots = inventory.max_slots.max(slot as u8 + 1);
        inventory.wieldables[slot] = Some(weapon);
        inventory.hand_quick_melee[slot] = HandQuickMelee::Pawns;
        self.registry.set_component(self.pawn, inventory).unwrap();
    }

    fn switch_speed(&mut self, switch: f32) {
        let speeds = WeaponSpeedComponent {
            descriptor: None,
            switch,
            attack: 1.0,
            reload: 1.0,
        };
        self.registry.set_component(self.pawn, speeds).unwrap();
    }

    fn payload(&self) -> TuningPayload {
        tuning_payload_for_pawn(
            &self.registry,
            self.pawn,
            &self.descriptors,
            None,
            &env(-9.81),
            &[],
            0,
        )
    }

    /// What one frame's look for changed tuning finds.
    fn changed(&self, sent: &TuningPayload) -> Option<Vec<u8>> {
        diff_live_for_test(
            sent,
            &self.registry,
            self.pawn,
            &self.descriptors,
            None,
            &env(-9.81),
            &[],
            0,
        )
    }

    fn send(&self, sent: &mut SentTuning, tick: u32) -> Option<usize> {
        tuning_control_if_changed(sent, CLIENT, self.payload(), tick)
            .map(|message| unwrap_tuning_bytes(message).len())
    }
}

/// The mean time of one of `FRAMES` looks.
fn frame_time(mut look: impl FnMut()) -> Duration {
    const FRAMES: u32 = 5_000;
    for _ in 0..200 {
        look();
    }
    let start = Instant::now();
    for _ in 0..FRAMES {
        look();
    }
    start.elapsed() / FRAMES
}

#[test]
#[ignore = "stress measurement: run with --release --ignored --nocapture"]
fn tuning_10_and_64_weapons_bytes_and_host_diff_time() {
    for carried in [10, 64] {
        // The last of them is the pickup.
        let mut host = Host::carrying(carried - 1);
        let mut sent = SentTuning::default();
        assert!(host.send(&mut sent, 0).is_some());
        host.pick_up(carried - 1);
        let pickup = host.send(&mut sent, 1).expect("a pickup is sent at once");

        let first = host.send(&mut SentTuning::default(), 0).unwrap();
        let (mut messages, mut per_second) = (0, 0);
        for tick in 0..TICKS_PER_SECOND {
            host.switch_speed(1.0 + (tick + 1) as f32 / 256.0);
            if let Some(bytes) = host.send(&mut sent, 2 + tick) {
                messages += 1;
                per_second += bytes;
            }
        }

        let held = host.payload();
        assert!(host.changed(&held).is_none());
        let unchanged = frame_time(|| assert!(black_box(host.changed(&held)).is_none()));
        host.switch_speed(3.0);
        let speed = frame_time(|| assert!(black_box(host.changed(&held)).is_some()));

        eprintln!(
            "tuning for a client with {carried} weapons:\n  \
             first send: {first} bytes\n  \
             a pickup: {pickup} bytes\n  \
             a switch speed that changes every tick: {per_second} bytes/s in {messages} messages\n  \
             host time per frame to find nothing changed: {unchanged:?}\n  \
             host time per frame to find and encode a changed speed: {speed:?}"
        );
        assert!(pickup < first, "a pickup sends its own slot alone");
    }
}
