//! The dock pair: a platform called, ridden up into the dock, and home by it.

use super::*;

const SHAFT_DOOR: &str = "dock_door_west";
const HALL_DOOR: &str = "dock_door_east";
const RIDE: &str = "dock_ride";
/// From the start to the landing, clear of the pumps.
const TO_THE_LANDING: [(f32, f32); 4] = [
    (-1408.0, 60.0),
    (-1200.0, 60.0),
    (-1100.0, 0.0),
    (-930.0, 0.0),
];
const ON_DECK: (f32, f32) = (-816.0, 0.0);
const DOCK: (f32, f32) = (0.0, 0.0);
/// In B's hall, past the reach of its door's trigger.
const HALL: (f32, f32) = (300.0, 0.0);

impl Walk {
    /// The platform rests at the landing.
    fn at_the_landing(&self) -> bool {
        self.open(RIDE)
    }

    fn press_the_console(&mut self) {
        self.face((-816.0, 128.0));
        self.tap(KeyCode::KeyE);
    }
}

#[test]
#[ignore = "the dock pair baked, and a GPU"]
fn a_seam_pair_walk_rides_into_the_dock_and_back() {
    let test = "a_seam_pair_walk_rides_into_the_dock_and_back";
    let Some(mut walk) = Walk::into("dock-seam", test) else {
        return;
    };
    // The platform comes down as they set out.
    walk.walk(&TO_THE_LANDING);
    let waited = walk.until("the platform is down", Walk::at_the_landing);
    println!("waited {waited} frames for it");

    // Sent off empty, it comes back when called.
    walk.walk(&[ON_DECK]);
    walk.press_the_console();
    walk.walk(&[(-930.0, 0.0)]);
    walk.until("it docks empty", |walk| walk.shut(RIDE));
    walk.until("the door shuts behind it", |walk| walk.shut(SHAFT_DOOR));
    walk.frames(60);
    assert_eq!(walk.map(), "a", "nobody rode");
    walk.walk(&[(-900.0, 90.0)]);
    walk.press_the_console();
    walk.walk(&[(-930.0, 0.0)]);
    walk.until("it is back", Walk::at_the_landing);

    // Ridden.
    walk.walk(&[ON_DECK]);
    walk.press_the_console();
    walk.until("it is under way", |walk| walk.mover(RIDE).0.started);
    walk.until("halfway up", |walk| walk.place().z > -200.0);
    assert!(walk.grounded(), "it carries them");
    let up = walk.until("it docks", |walk| walk.shut(RIDE));
    println!("docked {up} frames later, at {}", walk.place());
    while walk.map() == "a" {
        walk.frame();
        assert!(walk.shut(HALL_DOOR));
    }
    assert!(
        walk.shut(SHAFT_DOOR),
        "the maps change behind two shut doors"
    );
    walk.until("the way ahead opens", |walk| !walk.shut(HALL_DOOR));
    walk.walk(&[HALL]);
    walk.until("the door shut", |walk| walk.shut(HALL_DOOR));

    // Back in at a touch, and down.
    walk.walk(&[DOCK]);
    walk.until("home", |walk| walk.map() == "a");
    let down = walk.until("the ride down", Walk::at_the_landing);
    println!("down {down} frames later, at {}", walk.place());
    assert!(
        walk.grounded() && walk.place().z < -300.0,
        "it carried them"
    );
    walk.walk(&[(-930.0, 0.0), (-1100.0, 0.0)]);

    // Up once more, off the deck over the shaft, and called again.
    walk.walk(&[(-930.0, 0.0), ON_DECK]);
    walk.press_the_console();
    walk.until("halfway up", |walk| walk.place().z > -250.0);
    let off = (walk.place().x, walk.place().y + 120.0);
    walk.walk(&[off]);
    walk.until("they land", |walk| {
        walk.grounded() && walk.place().z < -300.0
    });
    println!("fell to {}", walk.place());
    walk.assert_no_fallback();
    assert_eq!(walk.crossings.len(), 2);
}
