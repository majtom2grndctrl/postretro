//! What `check` names for an instance that is not current, run as printed.
//!
//! See: context/lib/testing_guide.md

use super::test_mod::Mod;
use super::tests::version_of;

const PREFAB: &str = "prefabs/lamp.prefab.map";
const MAP: &str = "maps/hall.map";
const HEAD: &str = "{\n\"classname\" \"worldspawn\"\n\"mapversion\" \"220\"\n}\n";

const SQUARE: &str = "1 0 0 X 0 1 0 0 0 0 1 0 0 0 0 1";
const TURNED: &str = "0.7071067811865476 -0.7071067811865475 0 X 0.7071067811865475 \
                      0.7071067811865476 0 0 0 0 1 0 0 0 0 1";
const SCALED: &str = "2 0 0 X 0 1 0 0 0 0 1 0 0 0 0 1";
const TURNED_AND_SCALED: &str = "1.4142135623730951 -0.7071067811865475 0 X 1.4142135623730951 \
                                 0.7071067811865476 0 0 0 0 1 0 0 0 0 1";

fn lamp(x: usize, light: u32, group: &str) -> String {
    format!(
        "{{\n\"classname\" \"light\"\n\"origin\" \"{x} 0 0\"\n\"light\" \"{light}\"\n\
         \"_falloff_range\" \"512\"\n{group}}}\n"
    )
}

/// A map with one link of instances of `prefab`, each of a frame and how
/// bright its lamp is, 256 units apart. The prefab's lamp reads 300.
fn hall(prefab: &str, copies: &[(&str, u32)]) -> Mod {
    let hall = Mod::new();
    let source = format!("{HEAD}{}", lamp(0, 300, ""));
    hall.write(&format!("prefabs/{prefab}.prefab.map"), &source);
    let version = version_of(&source);
    let mut map = HEAD.to_string();
    for (at, (frame, light)) in copies.iter().enumerate() {
        let (id, x) = (at + 1, at * 256);
        let frame = frame.replace('X', &x.to_string());
        map.push_str(&format!(
            "{{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\
             \"_tb_name\" \"prefab:{prefab}@{version}\"\n\"_tb_id\" \"{id}\"\n\
             \"_tb_linked_group_id\" \"lamps\"\n\"_tb_transformation\" \"{frame}\"\n}}\n{}",
            lamp(x, *light, &format!("\"_tb_group\" \"{id}\"\n"))
        ));
    }
    hall.write(MAP, &map);
    hall
}

/// What `check` says of the one link of the hall.
fn told(hall: &Mod) -> String {
    let (_, report) = hall.json("check", &[MAP]);
    let findings = report["findings"].as_array().expect("findings");
    let mut told = findings
        .iter()
        .filter(|finding| finding["rule"] == "instance");
    let one = told.next().expect("a finding");
    assert!(told.next().is_none(), "{findings:?}");
    one["message"].as_str().expect("a message").to_string()
}

/// Each command of `verb` that `told` prints whole, as its words, with the
/// gaps filled in. Quotes hold no space here.
fn commands(told: &str, verb: &str) -> Vec<Vec<String>> {
    let quoted = told.split('`').skip(1).step_by(2);
    let quoted = quoted.filter(|quoted| quoted.starts_with(&format!("{verb} ")));
    let filled = quoted.map(|quoted| {
        let quoted = quoted.replace("<new name>", "new");
        quoted.replace("<x,y,z>", "0,0,0")
    });
    let words = |command: String| {
        command
            .replace('\'', "")
            .split(' ')
            .map(str::to_string)
            .collect()
    };
    filled.map(words).collect()
}

fn run(hall: &Mod, command: &[String]) {
    let words: Vec<&str> = command[1..].iter().map(String::as_str).collect();
    let ran = hall.run(&command[0], &words);
    assert_eq!(ran.code, 0, "{command:?}: {}", ran.stderr);
}

/// What `check` says, and the states once its one `extract` has run. `None`
/// where it names none.
fn extracted(hall: &Mod) -> (String, Option<Vec<String>>) {
    let told = told(hall);
    let commands = commands(&told, "extract");
    assert!(commands.len() < 2, "{told}");
    let states = commands.first().map(|command| {
        run(hall, command);
        hall.alike(MAP)
    });
    (told, states)
}

fn current(count: usize) -> Option<Vec<String>> {
    Some(vec!["current".to_string(); count])
}

const ONLY: &str = "nly the author can ";

// Regression: a report named an `extract` of a copy off the quarter turns,
// which always refuses.
#[test]
fn an_edit_is_saved_from_a_copy_on_the_quarter_turns() {
    let (told, states) = extracted(&hall("lamp", &[(TURNED, 9), (SQUARE, 9)]));
    assert!(told.contains("--overwrite` saves the edit"), "{told}");
    assert_eq!(states, current(2), "{told}");

    // The prefab changed since.
    let changed = hall("lamp", &[(TURNED, 9), (SQUARE, 9)]);
    changed.write(PREFAB, &format!("{HEAD}{}", lamp(0, 310, "")));
    let (told, states) = extracted(&changed);
    assert!(told.contains("--name <new name>"), "{told}");
    assert_eq!(states, current(2), "{told}");

    // The one that stands square holds no edit to save.
    for copies in [&[(TURNED, 9)][..], &[(TURNED, 9), (SQUARE, 300)]] {
        let (told, states) = extracted(&hall("lamp", copies));
        assert!(told.contains(&format!("{ONLY}save the edit")), "{told}");
        assert_eq!(states, None, "{told}");
    }
}

#[test]
fn a_prefab_with_no_file_is_made_anew_from_a_copy_on_the_quarter_turns() {
    let gone = |copies: &[(&str, u32)]| {
        let hall = hall("lamp", copies);
        std::fs::remove_file(hall.path(PREFAB)).expect("removes");
        extracted(&hall)
    };
    let (told, states) = gone(&[(TURNED, 300), (SQUARE, 300)]);
    assert!(told.contains("from git"), "{told}");
    assert_eq!(states, current(2), "{told}");

    let (told, states) = gone(&[(TURNED, 300)]);
    assert!(told.contains("from git"), "{told}");
    assert!(told.contains(&format!("{ONLY}make a prefab")), "{told}");
    assert_eq!(states, None, "{told}");
}

#[test]
fn a_scaled_copy_off_the_quarter_turns_is_the_authors_to_replace() {
    let (told, states) = extracted(&hall("lamp", &[(SCALED, 300)]));
    assert!(!told.contains(ONLY), "{told}");
    assert_eq!(states, current(1), "{told}");

    let (told, states) = extracted(&hall("lamp", &[(TURNED_AND_SCALED, 300)]));
    assert!(told.contains(&format!("{ONLY}replace it")), "{told}");
    assert_eq!(states, None, "{told}");

    let parted = hall("lamp", &[(SQUARE, 300), (TURNED_AND_SCALED, 300)]);
    let (told, states) = extracted(&parted);
    assert!(told.contains(&format!("{ONLY}replace it")), "{told}");
    assert_eq!(states, None, "{told}");
    let unlink = commands(&told, "unlink");
    assert_eq!(unlink.len(), 1, "{told}");
    run(&parted, &unlink[0]);
    let states: Vec<String> = parted
        .states(MAP)
        .into_iter()
        .map(|(_, link)| link)
        .collect();
    assert_eq!(states, ["current", "edited"]);
}

// Regression: `check` said that the file of such a prefab was gone, beside
// that very file, and to get it from git.
#[test]
fn a_prefab_whose_name_is_not_allowed_is_said_to_be() {
    let misnamed = hall("hall lamp", &[(SQUARE, 300)]);
    assert_eq!(misnamed.alike(MAP), ["no usable prefab"]);
    let (told, states) = extracted(&misnamed);
    assert!(told.contains("`hall lamp` names no prefab"), "{told}");
    assert!(!told.contains("from git"), "{told}");
    assert_eq!(states, current(1), "{told}");
}
