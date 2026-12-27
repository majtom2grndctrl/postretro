// Headless runs of the scripted-run fixture maps: the mod assembled in a temp
// folder, runspecs built in code, and measurements of the PNGs a run writes.
// Fixture: content/dev/maps/scripted-run.README.md
// See: docs/agent-runs.md · context/lib/rendering_pipeline.md §7.8

mod document;
mod fixture_mod;
mod part;
mod runspec;
mod sheet;
mod shot;
mod video;

use serde_json::Value;

// Each test file uses its own share of these.
#[allow(unused_imports)]
pub(crate) use document::{component, components, first_hit, of_player};
#[allow(unused_imports)]
pub(crate) use fixture_mod::{
    Captured, Failure, FixtureMod, STREAMING_VARIABLES, Variant, assert_same_pngs, sent_file,
    stand_in_encoder,
};
#[allow(unused_imports)]
pub(crate) use part::Part;
#[allow(unused_imports)]
pub(crate) use runspec::{Aim, Camera, Eye, Frame, Input, Mode, Run, Target, View};
#[allow(unused_imports)]
pub(crate) use sheet::Sheet;
#[allow(unused_imports)]
pub(crate) use shot::{Hue, Shot, centroid, differing_pixels, pixels_apart, shown_weights};
#[allow(unused_imports)]
pub(crate) use video::{Recorded, STAND_IN_MODE, Take, Video};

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

/// How far a standing player's eye is above the floor: 1.52 m.
const EYE_HEIGHT: f32 = 1.52 / UNIT;

/// The middle of the fuse that stands at `x`, `y`, seen by the player who stands
/// at `stand`.
const fn fuse(stand: [f32; 2], x: f32, y: f32) -> Target {
    Target {
        eye: [stand[0], stand[1], EYE_HEIGHT],
        at: [x, y, 20.0],
    }
}

/// The rooms of `scripted-run-effects` and what the player shoots there.
pub(crate) mod effects {
    use super::{MapPoint, Target, fuse};

    const STAND: [f32; 2] = [32.0, 1472.0];

    pub(crate) const PANELS: u32 = 0;
    pub(crate) const INSTALL_LANTERN: u32 = 1;
    pub(crate) const LATE_LANTERN: u32 = 2;
    pub(crate) const LATE_FOG: u32 = 3;
    pub(crate) const ANIMATED_FOG: u32 = 4;
    pub(crate) const EMITTER: u32 = 5;
    pub(crate) const BURST: u32 = 6;
    pub(crate) const CARRIED_LIGHT: u32 = 7;
    pub(crate) const SLIDER: u32 = 8;
    pub(crate) const CHANGER: u32 = 9;

    /// Killing it takes `glow_first` from dark to full.
    pub(crate) const FUSE_FIRST: Target = fuse(STAND, 120.0, 1504.0);
    /// Killing it takes `glow_later` from dark to full, gives the late fog its
    /// density and spawns the late lantern.
    pub(crate) const FUSE_LATER: Target = fuse(STAND, 120.0, 1568.0);
    /// Killing it sets a store value, waits, and sets another.
    pub(crate) const FUSE_STORE: Target = fuse(STAND, 120.0, 1632.0);
    /// Killing it removes the slider room's actor on the same tick.
    pub(crate) const FUSE_VANISH: Target = fuse(STAND, 64.0, 1632.0);

    pub(crate) const GLOW_FIRST: MapPoint = [152.0, 24.0, 64.0];
    pub(crate) const GLOW_LATER: MapPoint = [152.0, 64.0, 64.0];
}

/// What the player shoots in `scripted-run-approach`, and what shows it.
pub(crate) mod approach {
    use super::{Camera, MapPoint, Target, fuse};

    /// Killing it takes the entered room's glow panel from dark to full.
    pub(crate) const FUSE_GLOW: Target = fuse([32.0, 64.0], -20.0, 176.0);
    pub(crate) const GLOW: MapPoint = [2288.0, 232.0, 56.0];
    /// Faces the glow panel, across its room.
    pub(crate) const FACING_GLOW: Camera = Camera::new([2096.0, 232.0, 56.0], 0.0);
    /// Down the first leg, from the start.
    pub(crate) const AWAY_FROM_GLOW: Camera = Camera::new([48.0, 64.0, 56.0], 0.0);
}

/// The rooms of `scripted-run-actors` and what the player shoots there.
pub(crate) mod actors {
    use super::{Target, fuse};

    /// Fuse `index` of the row behind the player.
    const fn in_gallery(index: u32) -> Target {
        fuse([32.0, 1792.0], -128.0, 1648.0 + 48.0 * index as f32)
    }

    pub(crate) const SWINGER: u32 = 0;
    pub(crate) const LATE_SWINGER: u32 = 1;
    pub(crate) const GUARD: u32 = 2;
    pub(crate) const RAMPED_GHOSTS: u32 = 4;
    pub(crate) const ARMED_GHOSTS: u32 = 6;
    pub(crate) const TURNER: u32 = 11;
    pub(crate) const HALL: u32 = 12;

    /// Killing it spawns the late swinger.
    pub(crate) const FUSE_SPAWN: Target = in_gallery(0);
    /// Killing it swaps the guard's red weapon for a blue one.
    pub(crate) const FUSE_EQUIP: Target = in_gallery(1);
    /// Killing it arms link `ramped` and starts its colour ramp.
    pub(crate) const FUSE_ARM: Target = in_gallery(2);
    /// Killing it spawns a statue in the region of link `armed`.
    pub(crate) const FUSE_GHOST: Target = in_gallery(3);

    /// Killing it starts the turner's fade from paddle up to paddle right.
    pub(crate) const FUSE_FADE: Target = in_gallery(4);
    /// Killing it sends the turner's paddle left instead, 30 degrees above level.
    pub(crate) const FUSE_CUT: Target = in_gallery(5);
    /// Killing it sends the turner's paddle back up.
    pub(crate) const FUSE_RECUT: Target = in_gallery(6);

    /// Every actor stands this far along x in its room, but for the hall's. Its
    /// paddle turns about a point 1 m up.
    pub(crate) const ACTOR_X: f32 = 112.0;
    pub(crate) const PADDLE_PIVOT_Z: f32 = 39.4;
}

/// What moves in `scripted-run-slow`, and the cameras that see it.
pub(crate) mod slow {
    use super::{Camera, Eye, MapPoint, UNIT};

    /// Units a rocket covers in one tick, at 12 m/s.
    pub(crate) const ROCKET_STEP: f32 = 12.0 / 60.0 / UNIT;
    /// Where the second trap fires from.
    pub(crate) const STRIKING_MUZZLE: MapPoint = [240.0, 64.0, 60.0];
    /// Where its rocket, 0.1 m in radius, touches the far wall.
    pub(crate) const CONTACT_X: f32 = 320.0 - 0.1 / UNIT;
    /// How far a rocket's picture reaches from its middle: it is 0.5 m wide.
    pub(crate) const ROCKET_REACH: f32 = 0.25 / UNIT;

    /// What the gallery's camera sees, by its distance: the plane of both
    /// flights and of their ghosts, and the right wall behind it.
    pub(crate) const FLIGHT_DEPTH: f32 = 124.0;
    pub(crate) const WALL_DEPTH: f32 = 188.0;

    /// Sees both flights side on, map +x to its left.
    pub(crate) fn gallery() -> Eye {
        Eye {
            yaw_deg: -90.0,
            ..Camera::new([200.0, 64.0 + FLIGHT_DEPTH, 88.0], 0.0).into()
        }
    }

    /// Sees the block, the enemy and the particle move.
    pub(crate) const STAGE: Camera = Camera::new([8.0, 352.0, 64.0], 0.0);
}

/// `scripted-run-trigger`, where one rocket sets off a script.
pub(crate) mod trigger {
    use super::{Camera, Target, fuse};

    /// The rocket that kills it, fired from the player's spawn, runs the reaction.
    pub(crate) const FUSE: Target = fuse([32.0, 64.0], 140.0, 64.0);
    /// Sees all that the reaction starts and ends.
    pub(crate) const STAGE: Camera = Camera::new([8.0, 528.0, 64.0], 0.0);
}
