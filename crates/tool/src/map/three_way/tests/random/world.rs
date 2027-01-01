//! The map two runs start from: rooms in a row, each with some walls, lamps,
//! a door, a group with another in it, and a pair of linked copies.
//!
//! See: context/lib/testing_guide.md

use super::steps::Dice;
use super::tags::texture;
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::{map, worldspawn};
use crate::map::three_way::tests::bench::{edited, words};

pub(super) const ROOMS: usize = 4;
/// How many brushes a room has at most.
pub(super) const EACH_ROOM: usize = 8;
/// From one room's corner to the next one's.
pub(super) const ROOM: i32 = 2048;
/// How far a room's things stand from its corner.
pub(super) const SPAN: i32 = 512;

/// The recipe of one room, its brushes tagged from `first` up.
fn room(room: usize, dice: &mut Dice) -> Vec<String> {
    let x = room as i32 * ROOM;
    let mut brush = room * EACH_ROOM;
    let mut lines = Vec::new();
    let mut solid = |min: [i32; 3], size: [i32; 3], into: &str| {
        brush += 1;
        let [a, b, c] = [x + min[0], min[1], min[2]];
        let max = [a + size[0], b + size[1], c + size[2]];
        format!(
            "brush box {a},{b},{c}..{},{},{} --texture {}{into}",
            max[0],
            max[1],
            max[2],
            texture(brush - 1),
        )
    };
    let light = |tag: &str, at: [i32; 3], into: &str| {
        let [a, b, c] = [x + at[0], at[1], at[2]];
        format!(
            "add light --origin {a},{b},{c} light=300 _falloff_range=256 tag={tag}{room} \
             --undeclared{into}"
        )
    };
    lines.push(solid([0, 0, 0], [16, 256, 128], ""));
    lines.push(solid([496, 0, 0], [16, 256, 128], ""));
    for lamp in 0..1 + dice.below(3) {
        lines.push(light(
            &format!("e{lamp}-"),
            [64 + 96 * lamp as i32, 32, 96],
            "",
        ));
    }
    if dice.one_in(2) {
        lines.push(format!("d = {}", solid([224, 240, 0], [64, 16, 96], "")));
        let mut leaves = "@d";
        if dice.one_in(2) {
            lines.push(format!("f = {}", solid([288, 240, 0], [64, 16, 96], "")));
            leaves = "@d @f";
        }
        lines.push(format!(
            "add kinematic_mover {leaves} --all name=door{room} speed=90 tag=d{room} --undeclared"
        ));
    }
    if dice.one_in(3) {
        // Over the first lamps, or the nook.
        let y = [16, 304][dice.below(2)];
        lines.push(format!("r = {}", solid([32, y, 72], [112, 64, 48], "")));
        lines.push(format!(
            "add map_region @r name=den{room} tag=r{room} --undeclared"
        ));
    }
    if dice.one_in(2) {
        let layer = if dice.one_in(2) { "@y" } else { "" };
        if !layer.is_empty() {
            lines.push(format!("y = layer --name floor{room}"));
        }
        let into = if layer.is_empty() {
            String::new()
        } else {
            format!(" --into {layer}")
        };
        lines.push(format!("g = group --name nook{room}{into}"));
        lines.push(solid([64, 320, 0], [32, 32, 64], " --into @g"));
        lines.push(light("m0-", [80, 336, 80], " --into @g"));
        lines.push(light("e7-", [128, 336, 80], " --into @g"));
        if dice.one_in(2) {
            lines.push(format!("i = group --name shelf{room} --into @g"));
            lines.push(solid([160, 320, 0], [32, 32, 64], " --into @i"));
            lines.push(light("m1-", [176, 336, 80], " --into @i"));
        }
    }
    if dice.one_in(2) {
        lines.push(format!("p = group --name post{room}"));
        lines.push(solid([320, 320, 0], [16, 16, 64], " --into @p"));
        lines.push(light("m2-", [328, 328, 80], " --into @p"));
        lines.push(light("e8-", [360, 328, 80], " --into @p"));
        lines.push("clone @p --linked --by 0,96,0 --count 1".to_string());
    }
    lines
}

pub(super) fn base(hall: &Mod, dice: &mut Dice) -> String {
    let ground = map(&[worldspawn(&[])]);
    let lines: Vec<String> = (0..ROOMS)
        .flat_map(|number| {
            // Each room's names are its own.
            room(number, dice)
                .into_iter()
                .map(move |line| renamed(&line, number))
        })
        .collect();
    super::tags::apart(&edited(hall, &ground, &words(&lines)), "b")
}

/// A recipe binds a name once, so each room has names of its own.
fn renamed(line: &str, room: usize) -> String {
    let mut line = match line.split_once(" = ") {
        Some((name, rest)) if name.len() == 1 => format!("{name}{room} = {rest}"),
        _ => line.to_string(),
    };
    for name in ["d", "f", "r", "y", "g", "i", "p"] {
        line = format!("{line} ").replace(&format!("@{name} "), &format!("@{name}{room} "));
    }
    line.trim_end().to_string()
}
