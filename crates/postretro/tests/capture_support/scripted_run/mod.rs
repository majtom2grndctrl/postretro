// Headless runs of the scripted-run fixture maps: the mod assembled in a temp
// folder, runspecs built in code, and measurements of the PNGs a run writes.
// Fixture: content/dev/maps/scripted-run.README.md
// See: docs/agent-runs.md · context/lib/rendering_pipeline.md §7.8

mod document;
mod fixture_mod;
mod runspec;
mod shot;
mod video;

use serde_json::Value;

// Each test file uses its own share of these.
#[allow(unused_imports)]
pub(crate) use document::{component, components, of_player};
#[allow(unused_imports)]
pub(crate) use fixture_mod::{
    Captured, Failure, FixtureMod, STREAMING_VARIABLES, Variant, assert_same_pngs,
};
#[allow(unused_imports)]
pub(crate) use runspec::{Camera, Eye, Frame, Input, Mode, Run, Video, View};
#[allow(unused_imports)]
pub(crate) use shot::{Hue, Shot, centroid, differing_pixels, shown_weights};

/// Metres per map unit.
pub(crate) const UNIT: f32 = 0.0254;
/// The rooms of the effects and actors maps lie this far apart along y.
const ROOM_PITCH: f32 = 144.0;

/// Every length and point below is in map units, on the map's own axes: x is
/// ahead of every fixture camera, y to its left, z up.
pub(crate) type MapPoint = [f32; 3];

/// `point` in engine metres.
fn engine_point([x, y, z]: MapPoint) -> [f32; 3] {
    [-y * UNIT, z * UNIT, -x * UNIT]
}

/// An engine position in map units.
fn map_axes([x, y, z]: [f32; 3]) -> MapPoint {
    [-z / UNIT, -x / UNIT, y / UNIT]
}

/// An engine position from a dump, in map units.
pub(crate) fn map_point(position: &Value) -> MapPoint {
    map_axes([0, 1, 2].map(|axis| position[axis].as_f64().expect("a position") as f32))
}

/// The centre line of room `index`, along y.
pub(crate) fn room_y(index: u32) -> f32 {
    index as f32 * ROOM_PITCH + 64.0
}

/// The rooms of `scripted-run-effects` and what a scripted shot reaches there.
pub(crate) mod effects {
    use super::MapPoint;

    pub(crate) const PANELS: u32 = 0;
    pub(crate) const INSTALL_LANTERN: u32 = 1;
    pub(crate) const LATE_LANTERN: u32 = 2;
    pub(crate) const LATE_FOG: u32 = 3;
    pub(crate) const EMITTER: u32 = 5;
    pub(crate) const BURST: u32 = 6;
    pub(crate) const CARRIED_LIGHT: u32 = 7;
    pub(crate) const SLIDER: u32 = 8;

    /// Killing it takes `glow_first` from dark to full.
    pub(crate) const FUSE_FIRST: MapPoint = [80.0, 1504.0, 20.0];
    /// Killing it takes `glow_later` from dark to full, gives the late fog its
    /// density and spawns the late lantern.
    pub(crate) const FUSE_LATER: MapPoint = [80.0, 1568.0, 20.0];
    /// Killing it sets a store value, waits, and sets another.
    pub(crate) const FUSE_STORE: MapPoint = [80.0, 1632.0, 20.0];
    /// Killing the slider room's actor removes it on the same tick.
    pub(crate) const VANISHING: MapPoint = [72.0, 1176.0, 20.0];

    pub(crate) const GLOW_FIRST: MapPoint = [152.0, 24.0, 64.0];
    pub(crate) const GLOW_LATER: MapPoint = [152.0, 64.0, 64.0];
}

/// What a scripted shot reaches in `scripted-run-approach`, and what shows it.
pub(crate) mod approach {
    use super::{Camera, MapPoint};

    /// Killing it takes the entered room's glow panel from dark to full.
    pub(crate) const FUSE_GLOW: MapPoint = [60.0, 176.0, 20.0];
    pub(crate) const GLOW: MapPoint = [2288.0, 232.0, 56.0];
    /// Faces the glow panel, across its room.
    pub(crate) const FACING_GLOW: Camera = Camera::new([2096.0, 232.0, 56.0], 0.0);
    /// Down the first leg, from the start.
    pub(crate) const AWAY_FROM_GLOW: Camera = Camera::new([48.0, 64.0, 56.0], 0.0);
}

/// The rooms of `scripted-run-actors` and what a scripted shot reaches there.
pub(crate) mod actors {
    use super::MapPoint;

    pub(crate) const SWINGER: u32 = 0;
    pub(crate) const LATE_SWINGER: u32 = 1;
    pub(crate) const GUARD: u32 = 2;
    pub(crate) const RAMPED_GHOSTS: u32 = 4;
    pub(crate) const ARMED_GHOSTS: u32 = 6;
    pub(crate) const TURNER: u32 = 11;
    pub(crate) const HALL: u32 = 12;

    /// Killing it spawns the late swinger.
    pub(crate) const FUSE_SPAWN: MapPoint = [80.0, 1072.0, 20.0];
    /// Killing it swaps the guard's red weapon for a blue one.
    pub(crate) const FUSE_EQUIP: MapPoint = [80.0, 1136.0, 20.0];
    /// Killing it arms link `ramped` and starts its colour ramp.
    pub(crate) const FUSE_ARM: MapPoint = [80.0, 1200.0, 20.0];
    /// Killing it spawns a statue in the region of link `armed`.
    pub(crate) const FUSE_GHOST: MapPoint = [80.0, 1264.0, 20.0];

    /// Killing it starts the turner's fade from paddle up to paddle right.
    pub(crate) const FUSE_FADE: MapPoint = [80.0, 1328.0, 20.0];
    /// Killing it sends the turner's paddle left instead, 30 degrees above level.
    pub(crate) const FUSE_CUT: MapPoint = [80.0, 1392.0, 20.0];
    /// Killing it sends the turner's paddle back up.
    pub(crate) const FUSE_RECUT: MapPoint = [80.0, 1456.0, 20.0];

    /// Every actor stands this far along x in its room, but for the hall's. Its
    /// paddle turns about a point 1 m up.
    pub(crate) const ACTOR_X: f32 = 112.0;
    pub(crate) const PADDLE_PIVOT_Z: f32 = 39.4;
}
