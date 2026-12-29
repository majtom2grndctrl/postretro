//! When the host resends a pawn's tuning to the client that owns it.
//!
//! See: context/lib/networking.md §What gates, and what replicates instead

use std::collections::HashMap;

use postretro_combat_model::{EnvironmentTuning, TuningPayload};
use postretro_entities::{EntityRegistry, EntityTypeDescriptor};
use postretro_foundation::WeaponPlacementDescriptor;
use postretro_net::transport::NetServer;
use postretro_net::wire::{self, ServerControlMessage};

use crate::lifecycle::SlotPawns;
use crate::tuning_payload::encode_tuning_payload;
use crate::tuning_payload_for_pawn;

/// Host ticks between two resends that change nothing but the pawn's switch and
/// attack speeds: four a second, both on one clock. A speed can move every tick
/// (a decaying buff), and each change costs a whole payload. The client may hold
/// an old speed this long because the host times a switch from the durations its
/// press declares, and a swing by the speed its start declares.
pub(crate) const WEAPON_SPEED_RESEND_TICKS: u32 = 15;

/// Each participating slot's last sent tuning: the change detector, and the
/// clock that spaces out weapon-speed resends. Demotion removes the entry, so
/// the next promotion sends a fresh payload at once.
#[derive(Debug, Default)]
pub struct SentTuning(HashMap<u64, Sent>);

#[derive(Debug)]
struct Sent {
    payload: TuningPayload,
    /// The host tick a changed speed last went out on. `None` while the client
    /// holds the speeds its first payload carried.
    speed_changed_on: Option<u32>,
}

impl SentTuning {
    pub(crate) fn remove(&mut self, client_id: u64) {
        self.0.remove(&client_id);
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Whether `payload` is due on `host_tick`, recording it as sent if so. A
    /// speed held back stays due: callers ask again every frame with the
    /// current payload, so the last value always goes out.
    fn take_due(&mut self, client_id: u64, payload: &TuningPayload, host_tick: u32) -> bool {
        let mut speed_changed_on = None;
        if let Some(last) = self.0.get(&client_id) {
            if last.payload == *payload {
                return false;
            }
            speed_changed_on = last.speed_changed_on;
            if weapon_speeds(&last.payload) != weapon_speeds(payload) {
                let waiting = speed_changed_on
                    .is_some_and(|sent| host_tick.wrapping_sub(sent) < WEAPON_SPEED_RESEND_TICKS);
                if waiting && differs_only_in_weapon_speeds(&last.payload, payload) {
                    return false;
                }
                speed_changed_on = Some(host_tick);
            }
        }
        let payload = payload.clone();
        self.0.insert(
            client_id,
            Sent {
                payload,
                speed_changed_on,
            },
        );
        true
    }
}

fn differs_only_in_weapon_speeds(last: &TuningPayload, next: &TuningPayload) -> bool {
    *last
        == next
            .clone()
            .with_weapon_switch_speed(last.weapon_switch_speed)
            .with_weapon_attack_speed(last.weapon_attack_speed)
}

fn weapon_speeds(payload: &TuningPayload) -> [f32; 2] {
    [payload.weapon_switch_speed, payload.weapon_attack_speed]
}

/// Send `payload` when it is due: a first payload or any change at once, a
/// change to the weapon speeds alone at most every
/// [`WEAPON_SPEED_RESEND_TICKS`].
pub fn host_send_tuning_if_changed(
    server: &mut NetServer,
    last_sent_tuning: &mut SentTuning,
    client_id: u64,
    payload: TuningPayload,
    host_tick: u32,
) {
    if let Some(message) =
        tuning_control_if_changed(last_sent_tuning, client_id, payload, host_tick)
    {
        server.send_control(client_id, message);
    }
}

/// Rebuild every participating pawn's tuning payload and resend each one that
/// changed. Inventory and level-gravity changes have no dirty protocol; the
/// whole-struct dedupe is the change detector. The frame send path calls this
/// immediately before the snapshot send, so a change made on any tick reaches
/// the client in the same transport flush as (and queued ahead of) the first
/// snapshot simulated after it; the client drains Control before snapshots.
/// Only a repeated change to a weapon speed waits (`SentTuning`).
/// A slot with no pawn yet is skipped: its participation-entry send carries the
/// current values.
#[allow(clippy::too_many_arguments)]
pub fn host_resend_changed_tuning(
    server: &mut NetServer,
    slot_pawns: &SlotPawns,
    last_sent_tuning: &mut SentTuning,
    registry: &EntityRegistry,
    descriptors: &[EntityTypeDescriptor],
    default_weapon_placement: Option<&WeaponPlacementDescriptor>,
    environment: &EnvironmentTuning,
    life_state_names: &[String],
    life_state_table_revision: u8,
    host_tick: u32,
) {
    for client_id in server.participating_clients() {
        let Some(pawn) = slot_pawns.pawn_for(client_id) else {
            continue;
        };
        let payload = tuning_payload_for_pawn(
            registry,
            pawn,
            descriptors,
            default_weapon_placement,
            environment,
            life_state_names,
            life_state_table_revision,
        );
        host_send_tuning_if_changed(server, last_sent_tuning, client_id, payload, host_tick);
    }
}

/// The encoded Control message for `payload`, or `None` when it is not due.
pub(crate) fn tuning_control_if_changed(
    last_sent_tuning: &mut SentTuning,
    client_id: u64,
    payload: TuningPayload,
    host_tick: u32,
) -> Option<Vec<u8>> {
    last_sent_tuning
        .take_due(client_id, &payload, host_tick)
        .then(|| {
            wire::encode(&ServerControlMessage::Tuning(encode_tuning_payload(
                &payload,
            )))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT: u64 = 7;

    /// The switch speed, then the attack speed.
    type Speeds = [f32; 2];

    fn payload(speeds: Speeds, level_gravity: f32) -> TuningPayload {
        let environment = EnvironmentTuning {
            level_gravity,
            fluids: Default::default(),
            status_names: Vec::new(),
        };
        TuningPayload::new(None, Default::default(), environment)
            .with_weapon_switch_speed(speeds[0])
            .with_weapon_attack_speed(speeds[1])
    }

    /// Ask on every tick from `start` with the speeds `speeds_at` gives for its
    /// offset, and return each offset that sent, with what it sent.
    fn sends(
        sent: &mut SentTuning,
        start: u32,
        ticks: u32,
        speeds_at: impl Fn(u32) -> Speeds,
    ) -> Vec<(u32, Speeds)> {
        (0..ticks)
            .filter_map(|offset| {
                let speeds = speeds_at(offset);
                let tick = start.wrapping_add(offset);
                sent.take_due(CLIENT, &payload(speeds, 0.0), tick)
                    .then_some((offset, speeds))
            })
            .collect()
    }

    /// `value` for the switch speed alone, the attack speed alone, and both.
    fn each_way(value: f32) -> [Speeds; 3] {
        [[value, 1.0], [1.0, value], [value, value]]
    }

    #[test]
    fn moving_speeds_are_sent_four_times_a_second_and_always_end_on_their_last_values() {
        for way in 0..3 {
            let at = |value| each_way(value)[way];
            // Across the tick's wrap, which must neither stall nor hurry a send.
            for start in [100, u32::MAX - 20] {
                let mut sent = SentTuning::default();
                assert_eq!(sends(&mut sent, start, 1, |_| at(1.0)), [(0, at(1.0))]);
                // Moves on every tick to offset 40, then holds.
                let speeds_at = |offset: u32| at(2.0 + offset.min(40) as f32);
                assert_eq!(
                    sends(&mut sent, start.wrapping_add(1), 200, speeds_at),
                    [(0, at(2.0)), (15, at(17.0)), (30, at(32.0)), (45, at(42.0))]
                );
            }
        }
    }

    #[test]
    fn the_two_speeds_wait_on_one_clock() {
        let mut sent = SentTuning::default();
        assert!(sent.take_due(CLIENT, &payload([1.0, 1.0], 0.0), 100));
        assert!(sent.take_due(CLIENT, &payload([2.0, 1.0], 0.0), 101));
        assert!(!sent.take_due(CLIENT, &payload([2.0, 2.0], 0.0), 102));
        assert!(!sent.take_due(CLIENT, &payload([2.0, 2.0], 0.0), 115));
        assert!(sent.take_due(CLIENT, &payload([2.0, 2.0], 0.0), 116));
        assert!(!sent.take_due(CLIENT, &payload([3.0, 2.0], 0.0), 130));
        assert!(sent.take_due(CLIENT, &payload([3.0, 2.0], 0.0), 131));
    }

    #[test]
    fn one_change_after_a_quiet_spell_is_sent_at_once() {
        let mut sent = SentTuning::default();
        assert!(sent.take_due(CLIENT, &payload([1.0; 2], 0.0), 100));
        // The first payload starts no wait of its own.
        assert!(sent.take_due(CLIENT, &payload([1.5; 2], 0.0), 101));
        assert!(sent.take_due(CLIENT, &payload([2.0; 2], 0.0), 116));
    }

    #[test]
    fn a_speed_that_returns_to_the_one_sent_sends_nothing() {
        let mut sent = SentTuning::default();
        assert!(sent.take_due(CLIENT, &payload([1.0; 2], 0.0), 100));
        assert!(sent.take_due(CLIENT, &payload([2.0; 2], 0.0), 101));
        assert!(!sent.take_due(CLIENT, &payload([3.0; 2], 0.0), 102));
        for tick in 103..200 {
            assert!(!sent.take_due(CLIENT, &payload([2.0; 2], 0.0), tick));
        }
    }

    #[test]
    fn any_other_change_is_sent_at_once_with_the_speeds_of_that_moment() {
        for way in 0..3 {
            let mut sent = SentTuning::default();
            let mut due = |value, gravity, tick| {
                sent.take_due(CLIENT, &payload(each_way(value)[way], gravity), tick)
            };
            assert!(due(1.0, 0.0, 100));
            assert!(due(2.0, 0.0, 101));
            assert!(!due(3.0, 0.0, 102));
            assert!(due(3.0, -9.0, 103));
            // It carried a new speed, so the wait runs from it.
            assert!(!due(4.0, -9.0, 117));
            assert!(due(4.0, -9.0, 118));
            // One that carries no new speed moves no wait.
            assert!(due(4.0, -5.0, 119));
            assert!(due(5.0, -5.0, 133));
        }
    }

    #[test]
    fn clients_wait_apart_and_a_new_participation_waits_for_nothing() {
        let mut sent = SentTuning::default();
        for client in [CLIENT, CLIENT + 1] {
            assert!(sent.take_due(client, &payload([1.0; 2], 0.0), 100));
        }
        assert!(sent.take_due(CLIENT, &payload([2.0; 2], 0.0), 101));
        assert!(sent.take_due(CLIENT + 1, &payload([2.0; 2], 0.0), 102));
        assert!(!sent.take_due(CLIENT, &payload([3.0; 2], 0.0), 103));
        sent.remove(CLIENT);
        assert!(sent.take_due(CLIENT, &payload([3.0; 2], 0.0), 103));
        sent.clear();
        assert!(sent.take_due(CLIENT + 1, &payload([3.0; 2], 0.0), 104));
    }
}
