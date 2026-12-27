// The rooms that say where a sun's light goes when a ceiling shows a sky, for the unit and compile suites.
// The including module brings `box_brush_sides` into its own scope.
// See: context/lib/build_pipeline.md §Ray traversal

use super::box_brush_sides;

pub const WHITE: &str = "bounce/white";
/// The one texture that may show a sky.
pub const ROOF: &str = "bounce/roof";
/// The floor's west half, open to the ceiling.
pub const OPEN: &str = "bounce/open";
/// Its east half, under the blocker.
pub const SHADED: &str = "bounce/shaded";

/// Map-space points: over each half of the main room's floor, in the room
/// above, and in the room beside.
pub const OVER_OPEN: [f32; 3] = [-64.0, 0.0, 32.0];
pub const OVER_SHADED: [f32; 3] = [64.0, 0.0, 32.0];
pub const ABOVE: [f32; 3] = [40.0, 64.0, 200.0];
pub const BESIDE: [f32; 3] = [208.0, 0.0, 64.0];

/// A sun 15 degrees off straight down, tilted along map y, so nothing shifts
/// between the floor's halves.
pub const SUN: &str = "light_sun";
/// A point light in the room above.
pub const POINT_ABOVE: &str = "light";

/// What stands in and around the main room.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rooms {
    /// A solid room stands on the ceiling.
    pub room_above: bool,
    /// The blocker spans the whole room under the ceiling, not its east half.
    pub covered: bool,
}

/// The main room and the one beside it.
pub const LOW: Rooms = Rooms {
    room_above: false,
    covered: false,
};
/// [`LOW`] with a room on its ceiling.
pub const UNDER_A_ROOM: Rooms = Rooms {
    room_above: true,
    covered: false,
};
/// [`LOW`] with nothing of its floor open to the ceiling.
pub const COVERED: Rooms = Rooms {
    room_above: false,
    covered: true,
};

pub fn brush(min: [i32; 3], max: [i32; 3], texture: &str) -> String {
    box_brush_sides(min, max, [texture; 6])
}

/// The ceiling's place in [`brushes`].
pub const CEILING: usize = 2;

/// Four walls, 16 units thick, around x and y in `min..max`.
pub fn walls([x0, y0]: [i32; 2], [x1, y1]: [i32; 2], [low, high]: [i32; 2]) -> [String; 4] {
    let w = 16;
    [
        brush([x0 - w, y0 - w, low], [x0, y1 + w, high], WHITE),
        brush([x1, y0 - w, low], [x1 + w, y1 + w, high], WHITE),
        brush([x0, y0 - w, low], [x1, y0, high], WHITE),
        brush([x0, y1, low], [x1, y1 + w, high], WHITE),
    ]
}

/// The main room is x and y in ±128, z 0 to 128, under a ceiling whose
/// underside wears [`ROOF`]. A room with an ordinary ceiling shares its east
/// wall. The blocker is thicker than a bounce patch, so no patch of a wall it
/// meets spans both sides of it, and overhangs the floor's west half, so no
/// texel of the east half sees past its edge.
pub fn brushes(rooms: Rooms) -> Vec<String> {
    let under_roof = [WHITE, WHITE, WHITE, WHITE, ROOF, WHITE];
    let mut brushes = vec![
        brush([-144, -144, -16], [0, 144, 0], OPEN),
        brush([0, -144, -16], [144, 144, 0], SHADED),
        box_brush_sides([-144, -144, 128], [144, 144, 144], under_roof),
        brush(
            [if rooms.covered { -128 } else { -16 }, -128, 64],
            [128, 128, 112],
            WHITE,
        ),
        // The room beside.
        brush([144, -144, -16], [288, 144, 0], WHITE),
        brush([144, -144, 128], [288, 144, 144], WHITE),
        brush([272, -144, 0], [288, 144, 128], WHITE),
        brush([144, -144, 0], [272, -128, 128], WHITE),
        brush([144, 128, 0], [272, 144, 128], WHITE),
    ];
    brushes.extend(walls([-128, -128], [128, 128], [0, 128]));
    if rooms.room_above {
        brushes.extend(walls([-128, -128], [128, 128], [144, 272]));
        brushes.push(brush([-144, -144, 272], [144, 144, 288], WHITE));
    }
    brushes
}

/// A light of `classname` ([`SUN`] or [`POINT_ABOVE`]) with `keys` added.
pub fn light(classname: &str, keys: &str) -> String {
    let own = if classname == SUN {
        "\"origin\" \"-64 0 96\"\n\"light\" \"300\"\n\"angles\" \"-75 90 0\"\n\
         \"_angular_diameter\" \"0\"\n"
    } else {
        "\"origin\" \"0 0 200\"\n\"light\" \"1200\"\n\"_falloff_range\" \"1024\"\n\
         \"_light_size\" \"0\"\n"
    };
    format!("{{\n\"classname\" \"{classname}\"\n{own}{keys}}}\n")
}

/// The whole map: `rooms`, a worldspawn with `keys`, a player start, and
/// `entities`.
pub fn map(rooms: Rooms, keys: &str, entities: &str) -> String {
    with_brushes(&brushes(rooms), keys, entities)
}

/// [`map`] over brushes a test has changed.
pub fn with_brushes(brushes: &[String], keys: &str, entities: &str) -> String {
    format!(
        "{{\n\"classname\" \"worldspawn\"\n{keys}{}\n}}\n\
         {{\n\"classname\" \"player_spawn\"\n\"origin\" \"-64 64 32\"\n}}\n{entities}",
        brushes.join("\n")
    )
}
