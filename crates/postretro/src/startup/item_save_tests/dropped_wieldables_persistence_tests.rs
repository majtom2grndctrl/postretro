//! How long a dropped weapon outlasts its level: `droppedWieldables.keep`.

use glam::Vec3;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::{DescriptorProvenance, EntityId, Transform};

use super::super::item_level_fixture_tests::{PUT_DOWN, carries, standing};
use super::*;

const GUN: [i32; 2] = [-32, 0];
const LEVEL: &[Placed] = &[("revolver", GUN, &[])];

/// A weapon on the floor: where, its magazine and its mode.
type Lying = (Vec3, u32, Option<String>);

fn lying(playing: &Playing<'_>) -> Vec<Lying> {
    let session = playing.level.app.session.as_ref().unwrap();
    let registry = playing.level.ctx.registry.borrow();
    let weapons = session.touch_system.dropped_weapons();
    weapons
        .map(|dropped| {
            let weapon = registry
                .get_component::<WeaponComponent>(dropped.item)
                .unwrap();
            let at = registry.get_component::<Transform>(dropped.item).unwrap();
            let mode = weapon.attack_mode(weapon.applied_mode);
            (
                at.position,
                weapon.magazine,
                mode.map(|(_, mode)| mode.name.to_string()),
            )
        })
        .collect()
}

fn held(playing: &Playing<'_>) -> EntityId {
    let registry = playing.level.ctx.registry.borrow();
    let inventory = registry
        .get_component::<postretro_entities::components::inventory::Inventory>(playing.level.pawn)
        .unwrap();
    inventory.active_wieldable().expect("a weapon in hand")
}

/// Mark the weapon in hand, so that it is known again: `rounds` in it, and its
/// second mode.
fn mark(playing: &Playing<'_>, rounds: u32) {
    let weapon = held(playing);
    let mut registry = playing.level.ctx.registry.borrow_mut();
    let mut component = registry
        .get_component::<WeaponComponent>(weapon)
        .unwrap()
        .clone();
    component.magazine = rounds;
    component.restore_carried_mode(Some("fan"), "revolver");
    registry.set_component(weapon, component).unwrap();
}

/// Put down what is in hand, and step off it.
fn drop_at(playing: &mut Playing<'_>, at: [i32; 2]) {
    stand_on(&playing.level, at);
    playing.level.drop_pressed = true;
    playing.level.frame();
    stand_on(&playing.level, [96, 96]);
    playing.level.run(2);
}

/// Take the level's revolver, mark it and put it down.
fn leave_a_revolver(playing: &mut Playing<'_>) -> Vec<Lying> {
    playing.take_at(GUN);
    mark(playing, 2);
    drop_at(playing, AWAY);
    let left = lying(playing);
    assert_eq!(left.len(), 1);
    assert_eq!((left[0].1, left[0].2.as_deref()), (2, Some("fan")));
    left
}

fn same(now: &[Lying], left: &[Lying]) -> bool {
    now.len() == left.len()
        && now.iter().zip(left).all(|(now, left)| {
            now.0.distance(left.0) < 1e-3 && (now.1, &now.2) == (left.1, &left.2)
        })
}

fn with_rule(rule: &str) -> String {
    format!("{KEEP}, droppedWieldables: {{ {rule} }}")
}

#[test]
fn keep_level_run_never_across_continue_restart_seam_trade_loadout_and_crash() {
    for (rule, after_continue, after_fresh_start) in [
        ("", true, false),
        ("keep: \"level\"", true, false),
        ("keep: \"run\"", true, true),
        ("keep: \"never\"", false, false),
    ] {
        let game = game(&with_rule(rule), LEVEL);
        let dir = tempfile::tempdir().unwrap();
        let mut playing = game.begin(dir.path());
        let left = leave_a_revolver(&mut playing);
        let kept = |keeps: bool| if keeps { left.as_slice() } else { &[] };

        playing.quit_to_menu();
        playing.resume();
        assert!(
            same(&lying(&playing), kept(after_continue)),
            "{rule}: Continue"
        );
        // Its point is empty whatever becomes of the weapon.
        assert!(!playing.there("revolver"), "{rule}");
        assert_eq!(
            standing(&playing.level, "revolver"),
            usize::from(after_continue),
            "{rule}: once"
        );
        assert_eq!(carries(&playing.level, "revolver"), 0, "{rule}");

        // Before a checkpoint, then a crash.
        playing.checkpoint("bridge");
        let mut playing = playing.crash();
        playing.resume();
        assert!(
            same(&lying(&playing), kept(after_continue)),
            "{rule}: crash"
        );

        playing.restart();
        assert!(
            same(&lying(&playing), kept(after_fresh_start)),
            "{rule}: restartLevel"
        );
        assert!(playing.there("revolver"), "{rule}: the point is full");
        playing.go("hall");
        assert!(lying(&playing).is_empty(), "{rule}: another level");
        playing.go("arena");
        assert!(
            same(&lying(&playing), kept(after_fresh_start)),
            "{rule}: leaving and returning"
        );
        playing.quit_to_menu();
        playing.new_run(1);
        assert!(lying(&playing).is_empty(), "{rule}: a new run");
    }
}

/// When the run last saved.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Saved {
    AtTheStart,
    Holding,
    AfterTheDrop,
}

#[test]
fn a_weapon_put_down_before_quitting_is_there_once_after_it() {
    for (rule, of_loadout) in [(KEEP, false), (KEEP, true), (REVERT, false), (REVERT, true)] {
        for saved in [Saved::AtTheStart, Saved::Holding, Saved::AfterTheDrop] {
            for exits in [false, true] {
                let case = format!("{rule}, of the loadout {of_loadout}, {saved:?}, {exits}");
                let loadout = if of_loadout { "revolver" } else { "" };
                let ending = format!("export default saveMod({{ {rule} }}, [{loadout}]);");
                let game = game_ending(&ending, if of_loadout { &[] } else { LEVEL });
                let dir = tempfile::tempdir().unwrap();
                let mut playing = game.begin(dir.path());
                if !of_loadout {
                    playing.take_at(GUN);
                }
                assert_eq!(carries(&playing.level, "revolver"), 1, "{case}");
                if saved == Saved::Holding {
                    playing.save_run();
                }
                drop_at(&mut playing, AWAY);
                if saved == Saved::AfterTheDrop {
                    playing.save_run();
                }
                if exits {
                    playing = playing.exit();
                } else {
                    playing.quit_to_menu();
                }
                playing.resume();

                let found = (
                    carries(&playing.level, "revolver"),
                    lying(&playing).len(),
                    standing(&playing.level, "revolver"),
                );
                // In hand, put down, and for the taking.
                let expected = match saved {
                    _ if rule == KEEP => (0, 1, 1),
                    Saved::AfterTheDrop => (0, 1, 1),
                    Saved::Holding => (1, 0, 0),
                    Saved::AtTheStart if of_loadout => (1, 0, 0),
                    Saved::AtTheStart => (0, 0, 1),
                };
                assert_eq!(found, expected, "{case}");
            }
        }
    }
}

#[test]
fn one_saved_on_the_floor_and_picked_up_before_leaving_is_not_there_on_return() {
    let game = game(&with_rule("keep: \"run\""), LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    leave_a_revolver(&mut playing);
    playing.checkpoint("bridge");
    playing.take_at(PUT_DOWN);
    assert_eq!(carries(&playing.level, "revolver"), 1);
    playing.go("hall");
    playing.go("arena");
    assert!(lying(&playing).is_empty());
    assert_eq!(carries(&playing.level, "revolver"), 1);
}

// Walking onto an `auto` one after Continue takes it, its own dropper's alone too.
#[test]
fn a_weapon_found_after_continue_is_taken_by_walking_back_to_it() {
    for rule in ["", "visibleTo: \"dropper\""] {
        let game = game(&with_rule(rule), LEVEL);
        let dir = tempfile::tempdir().unwrap();
        let mut playing = game.begin(dir.path());
        leave_a_revolver(&mut playing);
        playing = playing.exit();
        playing.resume();
        assert_eq!(carries(&playing.level, "revolver"), 0, "{rule}");
        playing.take_at(PUT_DOWN);
        assert_eq!(carries(&playing.level, "revolver"), 1, "{rule}");
        assert!(lying(&playing).is_empty(), "{rule}");
    }
}

#[test]
fn a_floor_over_the_games_limit_loses_the_ones_dropped_longest_ago() {
    let many = [
        ("revolver", GUN, &[][..]),
        ("heirloom", [32, 0], &[][..]),
        ("shotgun", [96, 0], &[][..]),
    ];
    let many: &'static [Placed] = Box::leak(Box::new(many));
    let dir = tempfile::tempdir().unwrap();
    let wide = game(&with_rule("keep: \"run\""), many);
    let mut playing = wide.begin(dir.path());
    for (index, (_, at, _)) in many.iter().enumerate() {
        playing.take_at(*at);
        drop_at(&mut playing, [-32 + 64 * index as i32, -160]);
    }
    assert_eq!(lying(&playing).len(), 3);
    drop(playing.exit());

    // The mod changed meanwhile: its floor holds two.
    let narrow = game(&with_rule("keep: \"run\", max: 2"), many);
    let mut playing = narrow.boot(dir.path());
    playing.resume();
    let names = ["revolver", "heirloom", "shotgun"].map(|name| standing(&playing.level, name));
    assert_eq!(names, [0, 1, 1]);
}

#[test]
fn a_weapon_of_the_loadout_and_one_given_up_in_a_trade_lie_where_they_lay() {
    let ending = format!(
        r#"
        const musket = defineEntity({{
          canonicalName: "musket",
          components: {{
            weapon: {{ damage: 1, range: 64, resolution: "hitscan", primary: shot }},
            touchable: {{ mode: "press", radius: 3 }},
          }},
        }});
        const oneHanded = body([revolver]);
        (oneHanded.components as any).inventory = {{
          loadout: [revolver], slots: 1, whenFull: "trade",
        }};
        const game = saveMod({{ {KEEP} }}) as any;
        game.entities = [...items, revolver, musket, oneHanded];
        game.playerEvents = [];
        export default game;
        "#
    );
    let game = game_ending(&ending, &[("musket", [8, 0], &[])]);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    mark(&playing, 3);
    playing.buy_at(GUN);
    assert_eq!(carries(&playing.level, "musket"), 1, "traded for it");
    let left = lying(&playing);
    assert_eq!((left.len(), left[0].1), (1, 3));
    playing.quit_to_menu();
    playing.resume();
    assert!(same(&lying(&playing), &left));
    assert_eq!(carries(&playing.level, "musket"), 1);
    assert_eq!(carries(&playing.level, "revolver"), 0);
    assert!(!playing.there("musket"));
}

// One weapon's own rule changes only that weapon.
#[test]
fn a_weapon_that_says_to_keep_it_outlasts_the_level_alone() {
    const TWO: &[Placed] = &[("revolver", GUN, &[]), ("heirloom", [32, 0], &[])];
    let game = game(KEEP, TWO);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at(GUN);
    drop_at(&mut playing, AWAY);
    playing.take_at([32, 0]);
    drop_at(&mut playing, [96, -160]);
    playing.restart();
    let session = playing.level.app.session.as_ref().unwrap();
    let registry = playing.level.ctx.registry.borrow();
    let names: Vec<_> = session
        .touch_system
        .dropped_weapons()
        .map(|dropped| {
            let provenance = registry.get_component::<DescriptorProvenance>(dropped.item);
            provenance.unwrap().canonical_name.clone()
        })
        .collect();
    assert_eq!(names, ["heirloom"]);
}

#[test]
fn a_dropped_weapons_wait_starts_over_with_a_load() {
    const SECOND: usize = 60;
    let game = game(&with_rule("despawnMs: 1000"), LEVEL);
    let dir = tempfile::tempdir().unwrap();
    let mut playing = game.begin(dir.path());
    playing.take_at(GUN);
    drop_at(&mut playing, AWAY);
    playing.level.run(SECOND / 2);
    playing.quit_to_menu();
    playing.resume();
    playing.level.run(SECOND - 5);
    assert_eq!(lying(&playing).len(), 1, "a whole second again");
    playing.level.run(5);
    assert!(lying(&playing).is_empty());
}
