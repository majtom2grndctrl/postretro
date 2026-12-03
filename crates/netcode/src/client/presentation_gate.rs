// When a remote entity first draws: the participation epoch's opening window
// and the emergence gate for entities mapped after it.
// See: context/lib/networking.md §Time sync (Remote entities live on the render
// tick) · context/lib/entity_model.md §5

use std::collections::HashMap;

use postretro_net::wire::NetworkId;

/// The participation epoch's opening window, re-armed by every replication
/// reset (level unload, demotion) and by construction (first join).
///
/// The window lasts until the render tick reaches the tick of the epoch's first
/// accepted snapshot, and covers every frame before the render clock names a
/// tick. An entity mapped inside it draws its held baseline pose at once.
/// Neither "no snapshot accepted yet" nor "clock not yet named" can mark the
/// boundary: both resets keep the latest accepted sequence, and time sync
/// survives a level change, so the next epoch's first frame may already name a
/// render tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum OpeningWindow {
    /// Re-armed; the epoch's first snapshot is not accepted yet.
    #[default]
    Armed,
    /// Open until the render tick reaches this tick.
    Open { first_snapshot_tick: u32 },
    /// Every entity mapped from here on is gated.
    Closed,
}

/// Emergence state for interpolated remote entities.
///
/// A gated entity is mapped and materialized but undrawn until the render tick
/// reaches its first sample's tick and its pose there is not a starvation hold.
/// Bounded by the mapped remote entities: an entry leaves on emergence or when
/// its identity clears. One whose fresher samples never come stays hidden, as
/// any starved remote holds.
#[derive(Debug, Default)]
pub(crate) struct PresentationGate {
    window: OpeningWindow,
    /// Gated entity → the server tick of its first sample.
    hidden: HashMap<NetworkId, u32>,
}

/// What the sampler does with one mapped entity this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GateVerdict {
    /// Not gated: present as before.
    Present,
    /// Gated, the render tick reached its first sample and its pose there moves
    /// or truthfully holds: draw from this frame.
    Emerge,
    /// Gated and still ahead of the render tick: draw nothing.
    Hidden,
    /// Gated and the render tick reached its first sample, but its pose there
    /// would hold a starved buffer: draw nothing until a fresher sample arrives
    /// or a newer snapshot omits it.
    Deferred,
}

impl PresentationGate {
    /// Re-arm the opening window and drop every gate entry. Both replication
    /// resets call this with the identities they clear.
    pub(crate) fn reset(&mut self) {
        self.window = OpeningWindow::Armed;
        self.hidden.clear();
    }

    /// The client accepted a newest snapshot at `server_tick`. The first one
    /// after a reset opens the window.
    pub(crate) fn accept_snapshot(&mut self, server_tick: u32) {
        if self.window == OpeningWindow::Armed {
            self.window = OpeningWindow::Open {
                first_snapshot_tick: server_tick,
            };
        }
    }

    /// Advance the window with this frame's render tick, before any verdict.
    pub(crate) fn observe_render_tick(&mut self, render_server_tick: f64) {
        if let OpeningWindow::Open {
            first_snapshot_tick,
        } = self.window
            && render_server_tick >= f64::from(first_snapshot_tick)
        {
            self.window = OpeningWindow::Closed;
        }
    }

    /// A remote entity was newly mapped from a sample at `first_sample_tick`.
    /// Gated, and so undrawn, only once the opening window has closed. Returns
    /// whether it is gated.
    pub(crate) fn map_entity(&mut self, network_id: NetworkId, first_sample_tick: u32) -> bool {
        if self.window != OpeningWindow::Closed {
            return false;
        }
        self.hidden.insert(network_id, first_sample_tick);
        true
    }

    /// The verdict for `network_id` at `render_server_tick`. `starved` asks
    /// whether its pose at the render tick would hold a starved buffer; it runs
    /// only for a gated entity the render tick has reached. An `Emerge` verdict
    /// drops the entry, so the entity is ordinary from then on.
    pub(crate) fn verdict(
        &mut self,
        network_id: NetworkId,
        render_server_tick: f64,
        starved: impl FnOnce() -> bool,
    ) -> GateVerdict {
        let Some(&first_sample_tick) = self.hidden.get(&network_id) else {
            return GateVerdict::Present;
        };
        if render_server_tick < f64::from(first_sample_tick) {
            return GateVerdict::Hidden;
        }
        if starved() {
            return GateVerdict::Deferred;
        }
        self.hidden.remove(&network_id);
        GateVerdict::Emerge
    }

    /// Whether `network_id` is still gated.
    #[cfg(test)]
    pub(crate) fn is_hidden(&self, network_id: NetworkId) -> bool {
        self.hidden.contains_key(&network_id)
    }

    /// A gated entity's first sample tick: the earliest it emerges.
    pub(crate) fn hidden_until(&self, network_id: NetworkId) -> Option<u32> {
        self.hidden.get(&network_id).copied()
    }

    /// The identity cleared: forget its gate.
    pub(crate) fn forget(&mut self, network_id: NetworkId) {
        self.hidden.remove(&network_id);
    }

    /// Gate entries held: bounded by mapped remote entities.
    #[cfg(test)]
    pub(crate) fn hidden_len(&self) -> usize {
        self.hidden.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Research O1: the window is a marker the resets re-arm, ended by the render
    // tick reaching the epoch's first accepted snapshot; never "clock unnamed".
    #[test]
    fn opening_window_ungates_until_render_tick_reaches_first_snapshot_then_gates() {
        let mut gate = PresentationGate::default();
        // Before any snapshot or clock: inside the window.
        assert!(!gate.map_entity(NetworkId(1), 100));
        gate.accept_snapshot(100);
        gate.accept_snapshot(102);
        gate.observe_render_tick(99.5);
        assert!(
            !gate.map_entity(NetworkId(2), 102),
            "still inside the window"
        );
        gate.observe_render_tick(100.0);
        assert!(
            gate.map_entity(NetworkId(3), 104),
            "window closed at its first tick"
        );
        assert_eq!(
            gate.verdict(NetworkId(2), 100.0, || true),
            GateVerdict::Present
        );
        assert_eq!(
            gate.verdict(NetworkId(3), 103.9, || true),
            GateVerdict::Hidden
        );
        assert!(gate.is_hidden(NetworkId(3)));
        assert_eq!(
            gate.verdict(NetworkId(3), 104.0, || false),
            GateVerdict::Emerge
        );
        assert_eq!(
            gate.verdict(NetworkId(3), 104.1, || true),
            GateVerdict::Present
        );
        assert_eq!(gate.hidden_len(), 0);
    }

    // A relevel or demotion re-arms the window although the render clock keeps
    // naming a tick across it.
    #[test]
    fn reset_rearms_window_while_render_clock_keeps_running() {
        let mut gate = PresentationGate::default();
        gate.accept_snapshot(10);
        gate.observe_render_tick(20.0);
        assert!(gate.map_entity(NetworkId(1), 30));
        gate.reset();
        assert!(!gate.is_hidden(NetworkId(1)));
        gate.observe_render_tick(40.0);
        assert!(
            !gate.map_entity(NetworkId(2), 50),
            "re-armed before the epoch's first snapshot"
        );
        gate.accept_snapshot(60);
        gate.observe_render_tick(41.0);
        assert!(
            !gate.map_entity(NetworkId(3), 60),
            "open until the render tick reaches 60"
        );
        gate.observe_render_tick(60.0);
        assert!(gate.map_entity(NetworkId(4), 62));
    }

    // AC 18 (owner ruling): reaching the first sample is not enough while the
    // pose there would hold a starved buffer; the entry stays until it would not.
    #[test]
    fn starved_pose_defers_emergence_and_keeps_the_entry() {
        let mut gate = PresentationGate::default();
        gate.accept_snapshot(1);
        gate.observe_render_tick(1.0);
        assert!(gate.map_entity(NetworkId(5), 10));
        assert_eq!(
            gate.verdict(NetworkId(5), 9.0, || panic!(
                "not asked before the first sample"
            )),
            GateVerdict::Hidden
        );
        assert_eq!(
            gate.verdict(NetworkId(5), 10.0, || true),
            GateVerdict::Deferred
        );
        assert_eq!(
            gate.verdict(NetworkId(5), 12.0, || true),
            GateVerdict::Deferred
        );
        assert!(gate.is_hidden(NetworkId(5)));
        assert_eq!(
            gate.verdict(NetworkId(5), 13.0, || false),
            GateVerdict::Emerge
        );
        assert_eq!(gate.hidden_len(), 0);
    }

    #[test]
    fn forget_drops_a_gated_identity() {
        let mut gate = PresentationGate::default();
        gate.accept_snapshot(1);
        gate.observe_render_tick(1.0);
        assert!(gate.map_entity(NetworkId(9), 5));
        gate.forget(NetworkId(9));
        assert_eq!(
            gate.verdict(NetworkId(9), 0.0, || false),
            GateVerdict::Present
        );
        assert_eq!(gate.hidden_len(), 0);
    }
}
