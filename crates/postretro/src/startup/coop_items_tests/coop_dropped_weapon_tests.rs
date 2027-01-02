//! Weapons players let go of, and whose screens they lie on.

use super::*;

const HERE: Spot = [160, 0];
const ONE: &str = "{ loadout: [pistol], slots: 2 }";

/// `who` lets go of what they hold at [`HERE`] and steps away. Where it lies.
pub(super) fn drop_here(coop: &mut Coop, who: usize) -> Spot {
    coop.stand(who, HERE);
    coop.frames(ROUND_TRIP);
    coop.tap(who, KeyCode::KeyG);
    let lies = coop.spot_of(coop.dropped());
    coop.stand(who, ASIDE[who]);
    coop.frames(ROUND_TRIP);
    lies
}

fn droppers_alone(characters: &[Option<u8>]) -> Coop {
    let source = mod_of(ONE, r#"droppedWieldables: { visibleTo: "dropper" }"#);
    Coop::with(source, room(), characters)
}

#[test]
fn a_dropped_weapon_is_on_every_screen_unless_the_mod_says_otherwise() {
    let mut coop = Coop::with(mod_of(ONE, ""), room(), &[Some(1), Some(2)]);
    let lies = drop_here(&mut coop, 1);
    assert_eq!(coop.who_sees("pistol", lies), [0, 1, 2]);
}

#[test]
fn a_droppers_own_weapon_is_on_no_other_screen_and_no_other_key_takes_it() {
    for dropper in [HOST, 1] {
        let mut coop = droppers_alone(&[Some(1), Some(2)]);
        let lies = drop_here(&mut coop, dropper);
        assert_eq!(coop.who_sees("pistol", lies), [dropper]);

        for other in (0..=2).filter(|&who| who != dropper) {
            coop.face(other, lies);
            assert_eq!(coop.action(other).0, "none", "player {other}");
            for key in [KeyCode::KeyE, KeyCode::KeyT] {
                coop.tap(other, key);
            }
            assert_eq!(coop.arms(other), ["pistol"], "player {other}");
            assert_eq!(coop.dropped_count(), 1);
            coop.stand(other, ASIDE[other]);
        }

        coop.face(dropper, lies);
        assert_eq!(coop.action(dropper), ("item".into(), "pistol".into()));
        coop.tap(dropper, KeyCode::KeyE);
        assert_eq!(coop.arms(dropper), ["pistol"]);
        assert_eq!(coop.dropped_count(), 0);
    }
}

#[test]
fn a_dropper_finds_their_weapon_after_a_rejoin_and_after_their_seat_is_gone() {
    let mut coop = droppers_alone(&[Some(1)]);
    let lies = drop_here(&mut coop, 1);
    coop.leave(1);
    coop.frames(ROUND_TRIP);
    assert!(
        coop.drawn(HOST, "pistol").is_empty(),
        "nor while they are away"
    );
    coop.rejoin(1);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("pistol", lies), [1]);

    coop.leave(1);
    coop.outlast_the_holds();
    assert_eq!(coop.dropped_count(), 1, "a character may yet come back");
    coop.rejoin(1);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.who_sees("pistol", lies), [1]);
}

// Their character is saved on their own machine as they go, with empty hands. The
// host's `onQuit` is for who plays a run, and changes nothing for a guest.
#[test]
fn a_guest_who_drops_a_weapon_leaves_and_rejoins_finds_it_there_once() {
    for on_quit in ["keep", "revert"] {
        for seat_is_gone in [false, true] {
            let case = format!("{on_quit}, seat gone {seat_is_gone}");
            let keys = format!(r#"saves: {{ onQuit: "{on_quit}" }}"#);
            let dir = tempfile::tempdir().unwrap();
            let mut coop = Coop::hosting(mod_of(ONE, &keys), room());
            let who = coop.join_saving(Some(1), Some(dir.path().to_path_buf()));
            coop.stand(who, ASIDE[who]);
            coop.frames(ROUND_TRIP);
            assert_eq!(coop.arms(who), ["pistol"], "{case}");
            let lies = drop_here(&mut coop, who);

            coop.leave_with_their_character(who);
            if seat_is_gone {
                coop.outlast_the_holds();
            }
            coop.rejoin(who);
            coop.stand(who, ASIDE[who]);
            coop.frames(ROUND_TRIP);
            assert!(coop.arms(who).is_empty(), "{case}");
            assert_eq!(coop.dropped_count(), 1, "{case}");

            coop.face(who, lies);
            coop.tap(who, KeyCode::KeyE);
            assert_eq!(coop.arms(who), ["pistol"], "{case}");
            assert_eq!(coop.dropped_count(), 0, "{case}");
        }
    }
}

pub(super) const KEPT_FOR_ITS_DROPPER: &str =
    r#"droppedWieldables: { visibleTo: "dropper", keep: "run" }"#;

// Kept for the run, it is still theirs alone when the level is back.
#[test]
fn a_droppers_kept_weapon_is_on_their_screen_alone_after_a_return() {
    let source = mod_of(ONE, KEPT_FOR_ITS_DROPPER);
    for (dropper, character) in [(HOST, Some(1)), (1, Some(1)), (1, None)] {
        let mut coop = Coop::with(source.clone(), room(), &[character]);
        let lies = drop_here(&mut coop, dropper);
        coop.go_to(DESTINATION);
        assert_eq!(coop.dropped_count(), 0, "it lies in the other level");
        coop.go_to(SOURCE);
        assert_eq!(coop.dropped_count(), 1, "{dropper}, {character:?}");
        assert_eq!(coop.who_sees("pistol", lies), [dropper], "{character:?}");
    }
}

#[test]
fn a_kept_weapon_dropped_without_a_character_goes_with_their_seat_from_every_level() {
    let source = mod_of(ONE, KEPT_FOR_ITS_DROPPER);
    let mut coop = Coop::with(source, room(), &[None]);
    drop_here(&mut coop, 1);
    coop.go_to(DESTINATION);
    coop.leave(1);
    coop.outlast_the_holds();
    coop.friends.pop();
    coop.go_to(SOURCE);
    assert_eq!(coop.dropped_count(), 0);
}

#[test]
fn the_weapon_of_a_dropper_without_a_character_goes_with_their_seat() {
    let mut coop = droppers_alone(&[None]);
    drop_here(&mut coop, 1);
    coop.leave(1);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.dropped_count(), 1, "their seat is kept a while");
    coop.outlast_the_holds();
    assert_eq!(coop.dropped_count(), 0);
}

/// An enemy is never an item, so no rule for dropped weapons hides one.
#[test]
fn an_enemy_a_guest_puts_down_is_on_every_screen() {
    let source = mod_ending(
        r#"
        const beast = defineEntity({
          canonicalName: "beast",
          components: {
            health: { max: 50 },
            weapon: { damage: 1, range: 64, resolution: "hitscan", primary: shot },
            touchable: { mode: "auto", radius: 0.5 },
            behavior: {
              initial: "idle", moveSpeed: 3, transitions: {},
              activities: { idle: { animation: "idle", motion: "hold" } },
            },
          },
        } as never);
        export default defineMod({
          ...base,
          entities: [...items, beast, body({ loadout: [], slots: 2 })],
          droppedWieldables: { max: 1, visibleTo: "dropper", despawnMs: 1000 },
          itemSpawns: { respawnMs: 1000, perPlayer: true },
        });
        "#,
    );
    let mut map = room();
    let [x, y] = HERE;
    let origin = format!("{x} {y} {ITEM_Z}");
    map.entity(&[("classname", "beast"), ("origin", origin.as_str())], "");
    let mut coop = Coop::with(source, map, &[Some(1), Some(2)]);
    assert_eq!(coop.who_sees("beast", HERE), [0, 1, 2]);

    coop.stand(1, HERE);
    coop.frames(ROUND_TRIP);
    assert_eq!(coop.arms(1), ["beast"]);
    for who in 0..=2 {
        assert!(coop.drawn(who, "beast").is_empty(), "player {who}");
    }
    coop.stand(1, [320, 0]);
    coop.frames(ROUND_TRIP);
    coop.tap(1, KeyCode::KeyG);
    coop.stand(1, ASIDE[1]);
    // Longer than a dropped weapon would last.
    coop.frames(90);
    assert!(coop.arms(1).is_empty());
    for who in 0..=2 {
        assert_eq!(coop.drawn(who, "beast").len(), 1, "player {who}");
    }
}
