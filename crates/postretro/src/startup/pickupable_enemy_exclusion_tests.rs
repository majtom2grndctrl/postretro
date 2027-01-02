//! An enemy a player can pick up is never an item: nothing an item point or a
//! dropped weapon is ruled by reaches it.
//! See: context/lib/items.md §2 (Enemies are never items)

use postretro_entities::components::health::set_health_absolute;
use postretro_entities::{ComponentKind, DescriptorProvenance, EntityId, Transform};
use postretro_test_log_capture::LogCapture;

use super::item_level_fixture_tests::{
    AWAY, PUT_DOWN, carried, carries, install, mod_with, place, stand_on, standing,
};
use super::level_host::Level;
use super::map_groups_test_map::RoomMap;
use super::saved_game_fixture_tests::Game;

const BEAST: [i32; 2] = [-32, 0];
const GUN: [i32; 2] = [64, 0];
/// Half a second over `despawnMs` and `respawnMs`.
const LONG: usize = 90;

fn strict_mod(keys: &str) -> String {
    mod_with(&format!(
        "{STRICT}\nexport default defineMod({{ ...strict, {keys} }} as never);"
    ))
}

const STRICT: &str = r#"
        const beast = defineEntity({
          canonicalName: "beast",
          components: {
            health: { max: 50 },
            weapon: { damage: 1, range: 64, resolution: "hitscan", primary: shot },
            touchable: { mode: "auto", radius: 0.5 },
            behavior: standsStill,
          },
        });
        const took = defineReaction((on: PlayerEventParams) => on.player.grantResource(tokens, 1));
        const strict = {
          ...base,
          entities: [...items, beast, body([])],
          reactions: [took],
          playerEvents: [players().on(pickedUp(), [took])],
          droppedWieldables: { max: 1, visibleTo: "dropper", despawnMs: 1000 },
          itemSpawns: { respawnMs: 1000, perPlayer: true, keepTaken: true },
        };
"#;

fn beasts(level: &Level) -> Vec<EntityId> {
    let registry = level.ctx.registry.borrow();
    registry
        .iter_with_kind(ComponentKind::Brain)
        .map(|(id, _)| id)
        .filter(|&id| {
            registry
                .get_component::<DescriptorProvenance>(id)
                .is_ok_and(|provenance| provenance.canonical_name == "beast")
        })
        .collect()
}

fn dropped(level: &Level) -> usize {
    let session = level.app.session.as_ref().unwrap();
    session.touch_system.dropped_weapons().count()
}

/// Let go of what is in hand where nothing lies, and step off it.
fn drop_at(level: &mut Level, at: [i32; 2]) {
    stand_on(level, at);
    level.drop_pressed = true;
    level.frame();
    stand_on(level, [96, 96]);
    level.frame();
}

#[test]
fn enemy_ignores_item_spawn_and_dropped_rules_warns_on_point_keys_and_p46_continue_rules() {
    let mut map = RoomMap::for_copies(1);
    place(
        &mut map,
        "beast",
        BEAST,
        &[("respawn_ms", "1000"), ("price", "5")],
    );
    place(&mut map, "item_spawn", GUN, &[("item", "shotgun")]);
    place(&mut map, "item_spawn", [64, 96], &[("item", "beast")]);
    let log = LogCapture::start();
    let mut level = install(&strict_mod(""), map.compile());
    let warn = log::Level::Warn;
    log.assert_logged_once(
        warn,
        "`beast` is an enemy, never an item; `respawn_ms`, `price`",
    );
    log.assert_logged_once(warn, "`beast` is an AI enemy");
    assert_eq!(beasts(&level).len(), 1, "the one the map placed");

    // Taken, it leaves nothing behind and nothing comes back.
    let beast = beasts(&level)[0];
    stand_on(&level, BEAST);
    level.frame();
    assert_eq!(standing(&level, "beast"), 0);
    assert_eq!(carries(&level, "beast"), 1);
    stand_on(&level, AWAY);
    level.run(LONG);
    assert_eq!(beasts(&level), [beast]);
    assert_eq!(standing(&level, "beast"), 0);

    // Put down, no dropped rule is its: it has no dropper and no time, and it
    // takes no weapon's place on a floor that holds one.
    drop_at(&mut level, AWAY);
    assert_eq!((standing(&level, "beast"), dropped(&level)), (1, 0));
    stand_on(&level, GUN);
    level.frame();
    drop_at(&mut level, [0, -96]);
    assert_eq!(dropped(&level), 1);
    stand_on(&level, PUT_DOWN);
    level.frame();
    assert_eq!(standing(&level, "beast"), 0, "in hand again");
    drop_at(&mut level, AWAY);
    assert_eq!((standing(&level, "beast"), dropped(&level)), (1, 1));
    level.run(LONG);
    assert_eq!(dropped(&level), 0, "the weapon's time ran out");
    assert_eq!(standing(&level, "beast"), 1);

    // So does its body.
    set_health_absolute(&mut level.ctx.registry.borrow_mut(), beast, 0.0);
    level.run(LONG);
    assert_eq!(beasts(&level), [beast]);
    assert_eq!(standing(&level, "beast"), 1);
    assert_eq!(
        carried(&level, "tokens"),
        1,
        "the shotgun alone was an item"
    );
}

/// How many beasts there are, in the world or in hand, and how many lie for
/// somebody to take.
fn count(level: &Level) -> (usize, usize) {
    (beasts(level).len(), standing(level, "beast"))
}

fn stands_at(level: &Level, [x, y]: [i32; 2]) -> bool {
    let metres = super::map_groups_test_map::METRES_PER_MAP_UNIT;
    let beast = beasts(level)[0];
    let registry = level.ctx.registry.borrow();
    let at = registry.get_component::<Transform>(beast).unwrap().position;
    (at.z + x as f32 * metres).abs() < 0.1 && (at.x + y as f32 * metres).abs() < 0.1
}

#[test]
fn a_saved_run_finds_it_at_its_place_or_in_hand_and_never_twice() {
    let game = Game {
        source: strict_mod("saves: { characterSlots: 1, runSlots: 1 }"),
        levels: vec![
            (
                "den",
                Box::new(|| {
                    let mut map = RoomMap::for_copies(1);
                    place(&mut map, "beast", BEAST, &[]);
                    map.compile()
                }),
            ),
            ("field", Box::new(|| RoomMap::for_copies(1).compile())),
        ],
        run_slots: &[],
    };
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    let again = |playing: &mut super::saved_game_fixture_tests::Playing<'_>| {
        playing.quit_to_menu();
        playing.resume();
    };
    let take = |level: &mut Level, at| {
        stand_on(level, at);
        level.frame();
        stand_on(level, AWAY);
        level.frame();
        assert_eq!(carries(level, "beast"), 1);
    };
    again(&mut playing);
    assert_eq!(count(&playing.level), (1, 1));

    // Carried off and put down elsewhere, it is back where the map put it.
    take(&mut playing.level, BEAST);
    drop_at(&mut playing.level, AWAY);
    assert!(!stands_at(&playing.level, BEAST));
    again(&mut playing);
    assert_eq!(count(&playing.level), (1, 1));
    assert!(stands_at(&playing.level, BEAST));

    // In hand as the run saves, it is in hand, and nowhere else.
    take(&mut playing.level, BEAST);
    for _ in 0..2 {
        again(&mut playing);
        assert_eq!(carries(&playing.level, "beast"), 1);
        assert_eq!(count(&playing.level), (1, 0));
    }

    // Put down after that Continue, and saved again.
    drop_at(&mut playing.level, AWAY);
    again(&mut playing);
    assert_eq!(carries(&playing.level, "beast"), 0);
    assert_eq!(count(&playing.level), (1, 1));
    assert!(stands_at(&playing.level, BEAST));

    // Carried into another level and put down there, it is nobody's.
    take(&mut playing.level, BEAST);
    playing.go("field");
    assert_eq!(carries(&playing.level, "beast"), 1);
    drop_at(&mut playing.level, AWAY);
    assert_eq!(count(&playing.level), (1, 1));
    again(&mut playing);
    assert_eq!(count(&playing.level), (0, 0));
}
