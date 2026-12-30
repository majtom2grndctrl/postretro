//! The airlock pair: a fight, a button behind a plate, the chamber, and home.

use postretro_entities::ComponentKind;

use super::*;

const WEST: &str = "airlock_door_west";
const EAST: &str = "airlock_door_east";
const COVER: &str = "airlock_cover";
/// From the start to the fight's far side, clear of its screen and low covers.
const TO_THE_FIGHT: [(f32, f32); 6] = [
    (-1440.0, 320.0),
    (-1440.0, -200.0),
    (-1280.0, -240.0),
    (-960.0, -280.0),
    (-480.0, -280.0),
    (-480.0, 0.0),
];
/// In the booth's mouth, before the plate, and in the booth.
const AT_THE_PLATE: (f32, f32) = (-330.0, 176.0);
const AT_THE_BUTTON: (f32, f32) = (-290.0, 176.0);
const AT_THE_DOOR: (f32, f32) = (-290.0, 0.0);
const CHAMBER: (f32, f32) = (0.0, 0.0);
/// In each map's room, past the reach of its door's trigger.
const ROOM_A: (f32, f32) = (-440.0, 0.0);
const ROOM_B: (f32, f32) = (480.0, 0.0);

impl Walk {
    /// Press use towards the button from `place`, and step out of the booth.
    fn press(&mut self, place: (f32, f32)) {
        self.walk(&[AT_THE_PLATE, place]);
        self.face((-256.0, 176.0));
        self.tap(KeyCode::KeyE);
        self.walk(&[AT_THE_PLATE]);
    }

    fn guards(&self) -> Vec<EntityId> {
        let ctx = script_ctx(&self.rig.app);
        let registry = ctx.registry.borrow();
        let brains = registry.iter_with_kind(ComponentKind::Brain);
        let living = brains.map(|(id, _)| id).filter(|&id| {
            let tags = registry.get_tags(id).unwrap();
            tags.iter().any(|tag| tag == "airlock_guard") && !registry.npc_is_dead(id)
        });
        living.collect()
    }

    /// Leave one guard as a shot that killed them would.
    fn kill_a_guard(&mut self) {
        let guard = self.guards()[0];
        let ctx = script_ctx(&self.rig.app);
        let mut registry = ctx.registry.borrow_mut();
        let health = registry.get_component::<HealthComponent>(guard);
        let mut health = health.unwrap().clone();
        health.set_current_absolute(0.0);
        registry.set_component(guard, health).unwrap();
        assert!(registry.enter_npc_life_state(guard, "dead"));
    }

    /// Each of the airlock's lamps, as part of its authored brightness.
    fn lamps(&self) -> Vec<f32> {
        let app = &self.rig.app;
        let ctx = script_ctx(app);
        let time = app.presentation.script_time as f32;
        let bridge = &app.presentation.light_bridge;
        let lights = bridge.collect_all_as_map_lights(&ctx.registry.borrow(), time);
        let in_the_chamber = lights.into_iter().filter(|(light, _)| {
            let at = light.origin.map(|axis| (axis as f32 / UNIT).round() as i32);
            matches!(at, [0, 128, -96 | 96])
        });
        in_the_chamber.map(|(_, brightness)| brightness).collect()
    }
}

#[test]
#[ignore = "the airlock pair baked, and a GPU"]
fn a_seam_pair_walk_through_the_airlock_and_back() {
    let test = "a_seam_pair_walk_through_the_airlock_and_back";
    let Some(mut walk) = Walk::into("airlock-seam", test) else {
        return;
    };
    // The next map is a slow one: asked for in the fight, not there until later.
    walk.hold_the_load(true);
    walk.walk(&TO_THE_FIGHT);
    assert!(
        walk.rig.app.seam_transition.prefetch().is_some(),
        "it loads in the fight"
    );
    // No way in while a guard lives: not by the plate, nor by the door itself.
    walk.press(AT_THE_PLATE);
    walk.walk(&[ROOM_A, AT_THE_DOOR]);
    walk.frames(60);
    assert!(walk.shut(WEST) && walk.shut(COVER));
    for _ in 0..2 {
        walk.kill_a_guard();
        walk.frames(60);
        assert!(walk.shut(COVER), "a guard lives");
    }
    walk.kill_a_guard();
    assert_eq!(walk.guards(), []);
    walk.until("the plate is off the button", |walk| walk.open(COVER));

    // It is late: the lamps pulse until the player gives up.
    walk.press(AT_THE_BUTTON);
    assert!(!walk.shut(WEST), "the button opens the door");
    walk.walk(&[ROOM_A, CHAMBER]);
    walk.until("a wait", Walk::waits);
    let pulse: Vec<Vec<f32>> = (0..60)
        .map(|_| {
            walk.frame();
            walk.lamps()
        })
        .collect();
    let dimmest = pulse.iter().flatten().copied().fold(f32::MAX, f32::min);
    assert!(pulse[0].len() == 2 && dimmest < 0.4, "{pulse:?}");
    walk.walk(&[ROOM_A]);
    assert!(
        !walk.waits() && walk.lamps() == [1.0, 1.0],
        "{:?}",
        walk.lamps()
    );
    walk.until("the door shut", |walk| walk.shut(WEST));
    assert_eq!(walk.map(), "a");

    // In again, and through.
    walk.press(AT_THE_BUTTON);
    walk.walk(&[ROOM_A, CHAMBER]);
    walk.until("a wait", Walk::waits);
    walk.frames(30);
    walk.hold_the_load(false);
    let mut last = (Vec::new(), false);
    while walk.map() == "a" {
        last = (walk.lamps(), walk.shut(WEST) && walk.shut(EAST));
        walk.frame();
    }
    assert_eq!(
        last,
        (vec![1.0, 1.0], true),
        "A's last frame: its lamps, and both doors shut"
    );
    assert_eq!(walk.lamps(), [1.0, 1.0], "as B draws them");
    walk.until("the way ahead opens", |walk| !walk.shut(EAST));
    walk.walk(&[ROOM_B]);
    walk.until("the door shut", |walk| walk.shut(EAST));

    // Home, where the guards stand again and the button works.
    walk.walk(&[CHAMBER]);
    walk.until("home", |walk| walk.map() == "a");
    walk.walk(&[ROOM_A]);
    walk.until("the door shut", |walk| walk.shut(WEST));
    walk.press(AT_THE_BUTTON);
    assert!(!walk.shut(WEST), "the plate is off, with the guards alive");
    walk.assert_no_fallback();
    assert_eq!(walk.crossings.len(), 2);
}
