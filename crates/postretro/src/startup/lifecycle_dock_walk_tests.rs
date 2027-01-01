//! The dock pair: a platform called, ridden up into the dock, and home by it,
//! with one stored number that both maps read and move on.

use postretro_entities::ComponentKind;
use postretro_entities::components::light::LightComponent;
use postretro_scripting_core::slot_table::SlotValue;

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
/// The lamps' first two colours.
const RED: [f32; 3] = [1.0, 0.05, 0.03];
const AMBER: [f32; 3] = [1.0, 0.45, 0.02];

impl Walk {
    /// The platform rests at the landing.
    fn at_the_landing(&self) -> bool {
        self.open(RIDE)
    }

    fn press_the_console(&mut self) {
        self.face((-816.0, 128.0));
        self.tap(KeyCode::KeyE);
    }

    /// The number both maps share.
    fn lamp_step(&self) -> f32 {
        let ctx = script_ctx(&self.rig.app);
        let slots = ctx.slot_table.borrow();
        let slot = slots.get("dockSeam.lampStep").expect("the mod's store");
        match slot.value {
            Some(SlotValue::Number(step)) => step,
            ref other => panic!("{other:?}"),
        }
    }

    /// The colour each of the running map's tagged lamps is set to hold.
    fn lamp_colors(&self) -> Vec<Option<[f32; 3]>> {
        let ctx = script_ctx(&self.rig.app);
        let registry = ctx.registry.borrow();
        let lights = registry.iter_with_kind(ComponentKind::Light);
        let lamps = lights.filter(|&(id, _)| {
            let tags = registry.get_tags(id).unwrap();
            tags.iter().any(|tag| tag == "dock_lamp")
        });
        let colors = lamps.map(|(id, _)| {
            let light = registry.get_component::<LightComponent>(id).unwrap();
            let color = light.animation.as_ref()?.color.as_ref()?;
            Some(color.first()?.as_f32_3())
        });
        colors.collect()
    }
}

#[test]
#[ignore = "the dock pair baked, and a GPU"]
fn a_seam_pair_walk_rides_into_the_dock_and_back() {
    let test = "a_seam_pair_walk_rides_into_the_dock_and_back";
    let Some(mut walk) = Walk::into("dock-seam", test) else {
        return;
    };
    assert_eq!((walk.lamp_step(), walk.lamp_colors()), (0.0, vec![None; 2]));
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
        assert_eq!(walk.lamp_colors(), [None; 2], "A's, before any arrival");
        walk.frame();
        assert!(walk.shut(HALL_DOOR));
    }
    assert!(
        walk.shut(SHAFT_DOOR),
        "the maps change behind two shut doors"
    );
    walk.until("the way ahead opens", |walk| !walk.shut(HALL_DOOR));
    let counted = walk.until("B counts the arrival", |walk| walk.lamp_step() == 1.0);
    walk.frames(2);
    assert!(counted < 5, "at once");
    assert_eq!(walk.lamp_colors(), [Some(RED); 2], "and lights its lamps");
    walk.walk(&[HALL]);
    walk.until("the door shut", |walk| walk.shut(HALL_DOOR));

    // Back in at a touch, and down.
    walk.walk(&[DOCK]);
    walk.until("home", |walk| walk.map() == "a");
    let down = walk.until("the ride down", Walk::at_the_landing);
    assert_eq!(walk.lamp_step(), 2.0, "A counts on from what B wrote");
    assert_eq!(walk.lamp_colors(), [Some(AMBER); 2], "and shows it");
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
