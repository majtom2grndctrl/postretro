// The newest received sky-control record, held until presentation takes it.
// See: context/lib/networking.md §Current contract

use postretro_net::wire::WireSkyControls;

use super::ClientReplication;

impl ClientReplication {
    /// The record is level-scoped and whole, so the newest supersedes any
    /// untaken one; an envelope without a record leaves the held one alone.
    pub(super) fn receive_sky_controls(&mut self, record: Option<&WireSkyControls>) {
        if let Some(record) = record {
            self.sky_controls = Some(record.clone());
        }
    }

    /// The newest sky-control record received since the last take, if any.
    pub fn take_sky_controls(&mut self) -> Option<WireSkyControls> {
        self.sky_controls.take()
    }
}

#[cfg(test)]
mod tests {
    use postretro_entities::EntityRegistry;
    use postretro_net::wire::{SKY_CONTROL_SET, SnapshotMessage, WireSkyControl};

    use super::*;

    fn darkening(to: f32) -> WireSkyControls {
        WireSkyControls {
            controls: vec![WireSkyControl {
                name: "power".to_owned(),
                kind: SKY_CONTROL_SET,
                from: 1.0,
                to,
                start_time: 1.0,
                period_ms: 500.0,
            }],
        }
    }

    fn carrying(sequence: u32, record: Option<WireSkyControls>) -> SnapshotMessage {
        SnapshotMessage {
            sequence,
            server_tick: sequence * 2,
            records: Vec::new(),
            state_schema_fingerprint: [0; 32],
            state_records: Vec::new(),
            faction_sentiment_record: None,
            friendly_fire_record: None,
            ghost_audio: None,
            sky_controls: record,
            server_script_time: 0.0,
            level_tick: 0,
        }
    }

    // An overtaken snapshot never replaces a newer one's record, an envelope
    // without one leaves it, and demotion and unload drop it.
    #[test]
    fn the_newest_snapshots_record_is_held_until_taken_or_reset() {
        let mut registry = EntityRegistry::new();
        let mut client = ClientReplication::new();
        for (sequence, record) in [
            (3, Some(darkening(0.7))),
            (4, Some(darkening(0.4))),
            (2, Some(darkening(0.1))),
            (5, None),
        ] {
            client.apply_snapshot(&mut registry, &carrying(sequence, record));
        }
        assert_eq!(client.take_sky_controls(), Some(darkening(0.4)));
        assert_eq!(client.take_sky_controls(), None, "taken once");

        let none_moved = WireSkyControls::default();
        client.apply_snapshot(&mut registry, &carrying(6, Some(none_moved.clone())));
        assert_eq!(client.take_sky_controls(), Some(none_moved));

        for unload in [false, true] {
            let sequence = if unload { 20 } else { 10 };
            client.apply_snapshot(&mut registry, &carrying(sequence, Some(darkening(0.8))));
            if unload {
                let _ = client.reset_for_level_unload();
            } else {
                client.reset_for_demotion();
            }
            assert_eq!(client.take_sky_controls(), None, "unload={unload}");
        }
    }
}
