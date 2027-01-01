//! Three files of one map, and `merge` over them.
//!
//! See: context/lib/testing_guide.md

use crate::map::output::Output;
use crate::map::prefab::test_mod::Mod;

pub(super) const HALL: &str = r#"// Game: PostRetro
// Format: Valve
// entity 0
{
"classname" "worldspawn"
"mapversion" "220"
// brush 0
{
( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 ) test/grid64 [ 0 -1 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 0 0 0 ) ( 0 0 1 ) ( 1 0 0 ) test/grid64 [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 0 0 0 ) ( 1 0 0 ) ( 0 1 0 ) test/grid64 [ -1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( 64 64 64 ) ( 64 65 64 ) ( 65 64 64 ) test/grid64 [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1
( 64 64 64 ) ( 65 64 64 ) ( 64 64 65 ) test/grid64 [ -1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1
( 64 64 64 ) ( 64 64 65 ) ( 64 65 64 ) test/grid64 [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1
}
}
// entity 1
{
"classname" "light"
"origin" "200 0 32"
"name" "lamp"
"light" "200"
}
// entity 2
{
"classname" "info_player_start"
"origin" "-200 0 32"
"name" "start"
}
"#;

pub(super) const INPUTS: [&str; 3] = ["maps/base.map", "maps/ours.map", "maps/theirs.map"];
pub(super) const OUT: &str = "maps/hall.map";

/// What the commands make of `text`, each a verb and its words after the map.
#[track_caller]
pub(super) fn edited(hall: &Mod, text: &str, edits: &[&[&str]]) -> String {
    const FILE: &str = "maps/edited.map";
    hall.write(FILE, text);
    for edit in edits {
        let output = hall.run(edit[0], &[&[FILE], &edit[1..]].concat());
        assert_eq!(output.code, 0, "{edit:?}: {}", output.stderr);
    }
    hall.read(FILE)
}

/// What a recipe makes of `text`.
#[track_caller]
pub(super) fn applied(text: &str, recipe: &[&str]) -> String {
    crate::map::three_way::tests::bench::edited(&Mod::new(), text, recipe)
}

/// `base` and what each recipe makes of it, as [`INPUTS`].
#[track_caller]
pub(super) fn from(base: &str, ours: &[&str], theirs: &[&str]) -> Mod {
    let hall = Mod::new();
    let texts = [&[][..], ours, theirs].map(|recipe| applied(base, recipe));
    for (file, text) in INPUTS.iter().zip(texts) {
        hall.write(file, &text);
    }
    hall
}

/// [`HALL`] and what each side made of it, as [`INPUTS`].
#[track_caller]
pub(super) fn hall(ours: &[&[&str]], theirs: &[&[&str]]) -> Mod {
    let hall = Mod::new();
    let texts = [&[][..], ours, theirs].map(|edits| edited(&hall, HALL, edits));
    for (file, text) in INPUTS.iter().zip(texts) {
        hall.write(file, &text);
    }
    hall
}

/// `merge` over [`INPUTS`] into [`OUT`].
pub(super) fn merge(hall: &Mod, flags: &[&str]) -> Output {
    hall.run("merge", &[&INPUTS[..], &["-o", OUT], flags].concat())
}
