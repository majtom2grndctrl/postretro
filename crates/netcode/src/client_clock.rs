// The predicted-tick clock: the server tick at which the host will run the
// client's newest command. Live mover advance, snapshot mover apply and
// reconcile replay all read this one axis.
// See: context/lib/networking.md §Current contract (Predicted-tick clock)
//
// The clock is a base `(server_tick, client_tick)` pairing; the predicted tick
// is `base.server_tick + (newest_sent − base.client_tick)` in wrapping u32
// arithmetic. Counting by command tick makes the input ring's cap, teleport
// clears and unrecorded pre-merge commands irrelevant, wraps for free, and
// advances the clock by exactly one per predicted tick (one command each).
//
// Tick labels follow the snapshot stamp: a snapshot stamped S carries the
// movers as the host left them after S − 1 completed ticks, and the command it
// acks ran against that pose. Command `ack + k` runs against label `S + k`.

use postretro_net::wire::{EntityRecord, SnapshotMessage};

use crate::client::ClientReplication;
use crate::prediction::ClientPrediction;

/// The pairing the predicted tick counts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ClockBase {
    pub(crate) server_tick: u32,
    pub(crate) client_tick: u32,
}

/// What a newest snapshot did to the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rebase {
    /// A participation entry's first frame set the clock silently.
    EntrySet,
    /// The ack mapping moved the base.
    Ack,
    /// The clock runs on: a pre-ack snapshot after the entry frame, or a
    /// snapshot that is not the newest accepted (overtaken or duplicate).
    None,
}

/// Connection-scoped: lives in [`ClientPrediction`], which a level unload or
/// demotion never replaces, and only a participation entry's first frame sets
/// it outside the ack mapping.
#[derive(Debug, Clone, Default)]
pub(crate) struct PredictedTickClock {
    base: Option<ClockBase>,
    /// The transport participation epoch whose entry set has applied.
    entered_epoch: Option<u64>,
    /// The epoch the current receive pass drains under.
    receive_epoch: Option<u64>,
    /// This frame's receive pass applied the current entry's first snapshot:
    /// every newest snapshot it applies sets the clock silently and lands
    /// movers whole, and the frame's end ([`Self::end_frame`]) rebases a
    /// pre-ack set past the frame's own commands. Cleared at the next receive
    /// pass, and by [`Self::end_frame`] where the engine calls it.
    entry_frame: bool,
    /// The newest ack this entry's stream has carried. A newest snapshot with
    /// no local-pawn record leaves it standing: the host sends the owner's
    /// pawn in every snapshot until the owner acks one carrying its current
    /// cursor, in flight or not, so an omission means the host's cursor is
    /// still the newest one this client received.
    last_ack: Option<u32>,
}

impl PredictedTickClock {
    /// The base, once the first entry set it.
    #[cfg(test)]
    pub(crate) fn base(&self) -> Option<ClockBase> {
        self.base
    }

    /// The predicted tick when `newest_sent` is the newest command sent.
    pub(crate) fn predicted_tick(&self, newest_sent: u32) -> Option<u32> {
        self.server_tick_for_command(newest_sent)
    }

    /// The server tick the host runs command `client_tick` at, by the base.
    pub(crate) fn server_tick_for_command(&self, client_tick: u32) -> Option<u32> {
        let base = self.base?;
        Some(
            base.server_tick
                .wrapping_add(client_tick.wrapping_sub(base.client_tick)),
        )
    }

    /// Whether the current receive pass is a participation entry's first frame.
    pub(crate) fn in_entry_frame(&self) -> bool {
        self.entry_frame
    }

    /// The newest ack this entry has carried.
    #[cfg(test)]
    pub(crate) fn last_ack(&self) -> Option<u32> {
        self.last_ack
    }

    /// Start a receive pass under the transport's current participation epoch.
    pub(crate) fn begin_receive(&mut self, epoch: Option<u64>) {
        self.receive_epoch = epoch;
        self.entry_frame = false;
    }

    /// Rebase on a newest-accepted snapshot stamped `server_tick`, before its
    /// mover records apply. `ack` is its local-pawn record's ack, if it carried
    /// one; `newest_sent` the newest command the client has stamped.
    pub(crate) fn rebase_on_newest(
        &mut self,
        server_tick: u32,
        ack: Option<u32>,
        newest_sent: u32,
    ) -> Rebase {
        if self.base.is_none() || self.entered_epoch != self.receive_epoch {
            // A new participation entry: nothing is bound (an exit unbinds every
            // mover), so the set lands movers whole and nothing from the earlier
            // stream steers this one.
            self.entered_epoch = self.receive_epoch;
            self.entry_frame = true;
            self.last_ack = None;
        }
        if ack.is_some() {
            self.last_ack = ack;
        }
        match self.last_ack {
            Some(ack) => {
                // The unacked count floors at zero: a host cursor past the newest
                // sent command (a neutral walk after a client hitch) names the
                // snapshot's own tick, and the next predicted tick one after it.
                let client_tick = if (newest_sent.wrapping_sub(ack) as i32) < 0 {
                    newest_sent
                } else {
                    ack
                };
                self.base = Some(ClockBase {
                    server_tick,
                    client_tick,
                });
                if self.entry_frame {
                    Rebase::EntrySet
                } else {
                    Rebase::Ack
                }
            }
            None if self.entry_frame => {
                // Before the stream's first ack: the snapshot's tick plus only
                // the commands sent after this apply, so a handshake backlog never
                // enters the clock. The frame's end moves the count past this
                // frame's own commands too (`end_frame`).
                self.base = Some(ClockBase {
                    server_tick,
                    client_tick: newest_sent,
                });
                Rebase::EntrySet
            }
            None => Rebase::None,
        }
    }

    /// Close a frame, after its fixed ticks. At the end of a participation
    /// entry's first frame, while the stream is still unacked, the base moves
    /// to the newest snapshot's tick plus only the commands sent after this
    /// frame: the catch-up ticks of a frame that hitched while applying the
    /// entry are trimmed by the host's stream start like a handshake backlog,
    /// so they never enter the clock, and the first ack re-times only forward.
    /// Returns whether the base moved; a frame that sent no command since its
    /// applies, an entry frame that already acked, and every other frame leave
    /// it.
    pub(crate) fn end_frame(&mut self, newest_sent: u32) -> bool {
        if !std::mem::take(&mut self.entry_frame) || self.last_ack.is_some() {
            return false;
        }
        match self.base.as_mut() {
            Some(base) if base.client_tick != newest_sent => {
                base.client_tick = newest_sent;
                true
            }
            _ => false,
        }
    }

    /// Whether [`Self::end_frame`] would move the base now.
    pub(crate) fn end_frame_rebases(&self, newest_sent: u32) -> bool {
        self.entry_frame
            && self.last_ack.is_none()
            && self
                .base
                .is_some_and(|base| base.client_tick != newest_sent)
    }
}

/// The ack a snapshot's own-pawn record carries, if any. A `None` ack is no ack.
pub(crate) fn local_pawn_ack(snapshot: &SnapshotMessage) -> Option<u32> {
    snapshot.records.iter().find_map(|record| match record {
        EntityRecord::FullBaseline {
            local_player: true,
            last_processed_client_tick,
            ..
        }
        | EntityRecord::Delta {
            local_player: true,
            last_processed_client_tick,
            ..
        } => *last_processed_client_tick,
        _ => None,
    })
}

/// Start a client receive pass: the clock notes the transport's participation
/// epoch, so the frame applying a new entry's first snapshot sets it.
pub(crate) fn begin_client_receive(prediction: &mut ClientPrediction, epoch: Option<u64>) {
    prediction.clock_mut().begin_receive(epoch);
}

/// Close a client frame after its fixed ticks. At the end of an unacked
/// participation entry's first frame the clock rebases past the frame's own
/// commands ([`PredictedTickClock::end_frame`]) and every bound mover lands
/// whole on its newest sample stepped to the rebased tick, as the frame's
/// applies landed them. Returns the corrections; empty on every other frame.
pub(crate) fn end_client_frame(
    prediction: &mut ClientPrediction,
    replication: &mut ClientReplication,
    registry: &mut postretro_entities::EntityRegistry,
    tick_dt: f32,
) -> Vec<crate::client::MoverCorrection> {
    let newest_sent = prediction.newest_sent_client_tick();
    if !prediction.clock_mut().end_frame(newest_sent) {
        return Vec::new();
    }
    let Some(target) = prediction.predicted_server_tick() else {
        return Vec::new();
    };
    replication.land_bound_movers_whole_at(registry, target, tick_dt)
}

/// Rebase the clock on `snapshot` when it is the newest yet accepted (never
/// an overtaken or duplicate one), before any of its records apply, and return
/// the tick its mover records step to: the clock after the rebase. Within an
/// entry's first frame movers land whole. Before any entry has set the clock
/// (an overtaken snapshot ahead of every newest one) the target is the
/// snapshot's own tick, with [`Rebase::None`].
pub(crate) fn prepare_snapshot_apply(
    prediction: &mut ClientPrediction,
    replication: &mut ClientReplication,
    snapshot: &SnapshotMessage,
) -> (u32, Rebase) {
    let rebase = if replication.would_accept_as_newest(snapshot.sequence) {
        let newest_sent = prediction.newest_sent_client_tick();
        prediction.clock_mut().rebase_on_newest(
            snapshot.server_tick,
            local_pawn_ack(snapshot),
            newest_sent,
        )
    } else {
        Rebase::None
    };
    replication.set_movers_land_whole(prediction.clock().in_entry_frame());
    let target = prediction
        .predicted_server_tick()
        .unwrap_or(snapshot.server_tick);
    (target, rebase)
}

#[cfg(test)]
#[path = "client_clock_tests.rs"]
mod tests;
