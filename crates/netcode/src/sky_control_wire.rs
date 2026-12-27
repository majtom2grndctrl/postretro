// Engine <-> wire conversion for the level-scoped sky-control record: each control a script moved, by name.
// See: context/lib/networking.md §Current contract

use postretro_foundation::{SkyControlMove, SkyControlPath};
use postretro_net::wire::{SKY_CONTROL_PLAY, SKY_CONTROL_SET, WireSkyControl, WireSkyControls};

/// The host's always-on record: each control a script has moved, with its last
/// call as the host holds it, on the host's script clock. No limiter's work
/// reaches it.
#[must_use]
pub fn sky_controls_to_wire(moved: &[(String, SkyControlMove)]) -> WireSkyControls {
    let controls = moved
        .iter()
        .map(|(name, last)| {
            let (kind, from, to) = match last.path {
                SkyControlPath::Set { from, to } => (SKY_CONTROL_SET, from, to),
                SkyControlPath::Play => (SKY_CONTROL_PLAY, 0.0, 1.0),
            };
            WireSkyControl {
                name: name.clone(),
                kind,
                from,
                to,
                start_time: last.start_time,
                period_ms: last.period_ms,
            }
        })
        .collect();
    WireSkyControls { controls }
}

/// The controls a validated record carries, still on the host's script clock:
/// the receiving client judges each start time before it draws.
#[must_use]
pub fn sky_controls_from_wire(record: WireSkyControls) -> Vec<(String, SkyControlMove)> {
    let read = |control: WireSkyControl| {
        let path = match control.kind {
            SKY_CONTROL_PLAY => SkyControlPath::Play,
            _ => SkyControlPath::Set {
                from: control.from,
                to: control.to,
            },
        };
        let last = SkyControlMove {
            path,
            start_time: control.start_time,
            period_ms: control.period_ms,
        };
        (control.name, last)
    };
    record.controls.into_iter().map(read).collect()
}

#[cfg(test)]
mod tests {
    use postretro_level_format::sky::{MAX_SKY_CONTROLS, MAX_SKY_NAME_BYTES};
    use postretro_net::wire::{MAX_WIRE_SKY_CONTROL_NAME_BYTES, MAX_WIRE_SKY_CONTROLS};

    use super::*;

    // The wire crate knows no level, so it keeps its own two bounds.
    #[test]
    fn the_wire_takes_every_control_a_level_may_hold() {
        assert_eq!(MAX_WIRE_SKY_CONTROLS, MAX_SKY_CONTROLS);
        assert_eq!(MAX_WIRE_SKY_CONTROL_NAME_BYTES, MAX_SKY_NAME_BYTES);
    }

    #[test]
    fn a_set_and_a_play_survive_the_codec_with_their_host_start_times() {
        let moved = vec![
            (
                "power".to_owned(),
                SkyControlMove {
                    path: SkyControlPath::Set { from: 0.7, to: 0.0 },
                    start_time: 12.75,
                    period_ms: 6000.0,
                },
            ),
            (
                "strike".to_owned(),
                SkyControlMove {
                    path: SkyControlPath::Play,
                    start_time: 1.0 / 3.0,
                    period_ms: 400.0,
                },
            ),
        ];
        let wire = sky_controls_to_wire(&moved);
        assert_eq!(wire.validate(), Ok(()));
        let bytes = postretro_net::wire::encode(&wire);
        let decoded: WireSkyControls = postretro_net::wire::decode(&bytes).unwrap();
        assert_eq!(sky_controls_from_wire(decoded), moved);
        assert_eq!(sky_controls_to_wire(&[]), WireSkyControls::default());
    }
}
