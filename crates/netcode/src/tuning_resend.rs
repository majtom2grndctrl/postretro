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

/// Host ticks between two resends that change nothing but the weapon switch
/// speed: four a second. A speed can move every tick (a decaying buff), and
/// each change costs a whole payload. The client may hold an old speed this
/// long because the host times a switch from the durations its press declares.
pub(crate) const SWITCH_SPEED_RESEND_TICKS: u32 = 15;

/// Each participating slot's last sent tuning: the change detector, and the
/// clock that spaces out switch-speed resends. Demotion removes the entry, so
/// the next promotion sends a fresh payload at once.
#[derive(Debug, Default)]
pub struct SentTuning(HashMap<u64, Sent>);

#[derive(Debug)]
struct Sent {
    payload: TuningPayload,
    /// The host tick a changed switch speed last went out on. `None` while the
    /// client holds the speed its first payload carried.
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
            if last.payload.weapon_switch_speed != payload.weapon_switch_speed {
                let waiting = speed_changed_on
                    .is_some_and(|sent| host_tick.wrapping_sub(sent) < SWITCH_SPEED_RESEND_TICKS);
                if waiting && differs_only_in_switch_speed(&last.payload, payload) {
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

fn differs_only_in_switch_speed(last: &TuningPayload, next: &TuningPayload) -> bool {
    *last
        == next
            .clone()
            .with_weapon_switch_speed(last.weapon_switch_speed)
}

/// Send `payload` when it is due: a first payload or any change at once, a
/// change to the switch speed alone at most every
/// [`SWITCH_SPEED_RESEND_TICKS`].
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
/// Only a repeated change to the switch speed waits (`SentTuning`).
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

    fn payload(speed: f32, level_gravity: f32) -> TuningPayload {
        let environment = EnvironmentTuning {
            level_gravity,
            fluids: Default::default(),
            status_names: Vec::new(),
        };
        TuningPayload::new(None, Default::default(), environment).with_weapon_switch_speed(speed)
    }

    /// Ask on every tick from `start` with the speed `speed_at` gives for its
    /// offset, and return each offset that sent, with what it sent.
    fn sends(
        sent: &mut SentTuning,
        start: u32,
        ticks: u32,
        speed_at: impl Fn(u32) -> f32,
    ) -> Vec<(u32, f32)> {
        (0..ticks)
            .filter_map(|offset| {
                let speed = speed_at(offset);
                let tick = start.wrapping_add(offset);
                sent.take_due(CLIENT, &payload(speed, 0.0), tick)
                    .then_some((offset, speed))
            })
            .collect()
    }

    #[test]
    fn a_moving_speed_is_sent_four_times_a_second_and_always_ends_on_its_last_value() {
        // Across the tick's wrap, which must neither stall nor hurry a send.
        for start in [100, u32::MAX - 20] {
            let mut sent = SentTuning::default();
            assert_eq!(sends(&mut sent, start, 1, |_| 1.0), [(0, 1.0)]);
            // Moves on every tick to offset 40, then holds.
            let speed_at = |offset: u32| 2.0 + offset.min(40) as f32;
            assert_eq!(
                sends(&mut sent, start.wrapping_add(1), 200, speed_at),
                [(0, 2.0), (15, 17.0), (30, 32.0), (45, 42.0)]
            );
        }
    }

    #[test]
    fn one_change_after_a_quiet_spell_is_sent_at_once() {
        let mut sent = SentTuning::default();
        assert!(sent.take_due(CLIENT, &payload(1.0, 0.0), 100));
        // The first payload starts no wait of its own.
        assert!(sent.take_due(CLIENT, &payload(1.5, 0.0), 101));
        assert!(sent.take_due(CLIENT, &payload(2.0, 0.0), 116));
    }

    #[test]
    fn a_speed_that_returns_to_the_one_sent_sends_nothing() {
        let mut sent = SentTuning::default();
        assert!(sent.take_due(CLIENT, &payload(1.0, 0.0), 100));
        assert!(sent.take_due(CLIENT, &payload(2.0, 0.0), 101));
        assert!(!sent.take_due(CLIENT, &payload(3.0, 0.0), 102));
        for tick in 103..200 {
            assert!(!sent.take_due(CLIENT, &payload(2.0, 0.0), tick));
        }
    }

    #[test]
    fn any_other_change_is_sent_at_once_with_the_speed_of_that_moment() {
        let mut sent = SentTuning::default();
        assert!(sent.take_due(CLIENT, &payload(1.0, 0.0), 100));
        assert!(sent.take_due(CLIENT, &payload(2.0, 0.0), 101));
        assert!(!sent.take_due(CLIENT, &payload(3.0, 0.0), 102));
        assert!(sent.take_due(CLIENT, &payload(3.0, -9.0), 103));
        // It carried a new speed, so the wait runs from it.
        assert!(!sent.take_due(CLIENT, &payload(4.0, -9.0), 117));
        assert!(sent.take_due(CLIENT, &payload(4.0, -9.0), 118));
        // One that carries no new speed moves no wait.
        assert!(sent.take_due(CLIENT, &payload(4.0, -5.0), 119));
        assert!(sent.take_due(CLIENT, &payload(5.0, -5.0), 133));
    }

    #[test]
    fn clients_wait_apart_and_a_new_participation_waits_for_nothing() {
        let mut sent = SentTuning::default();
        for client in [CLIENT, CLIENT + 1] {
            assert!(sent.take_due(client, &payload(1.0, 0.0), 100));
        }
        assert!(sent.take_due(CLIENT, &payload(2.0, 0.0), 101));
        assert!(sent.take_due(CLIENT + 1, &payload(2.0, 0.0), 102));
        assert!(!sent.take_due(CLIENT, &payload(3.0, 0.0), 103));
        sent.remove(CLIENT);
        assert!(sent.take_due(CLIENT, &payload(3.0, 0.0), 103));
        sent.clear();
        assert!(sent.take_due(CLIENT + 1, &payload(3.0, 0.0), 104));
    }
}
