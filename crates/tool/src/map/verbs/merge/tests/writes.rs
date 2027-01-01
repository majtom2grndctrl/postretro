//! What a merge leaves beside the map: the record of its write, and the
//! locks it held to.

use super::bench::{HALL, INPUTS, OUT, hall, merge};
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::{entity, plain};

/// `ls` of the merged map, whose stderr warns of a lost write.
#[track_caller]
fn read_back(hall: &Mod) -> String {
    let output = hall.run("ls", &[OUT]);
    assert_eq!(output.code, 0);
    output.stderr
}

#[test]
fn a_merge_ends_the_record_of_the_write_before_it() {
    // Another key of the light that write changed.
    let hall = hall(&[], &[&["set", "name:lamp", "_falloff_range=99"]]);
    hall.write(OUT, HALL);
    assert_eq!(hall.run("set", &[OUT, "name:lamp", "light=300"]).code, 0);
    hall.write(INPUTS[1], &hall.read(OUT));

    let output = merge(&hall, &[]);

    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(output.stderr, "", "ours holds the last write");
    assert!(
        hall.read(OUT)
            .contains("\"light\" \"300\"\n\"_falloff_range\" \"99\"")
    );
    assert_eq!(read_back(&hall), "");
}

#[test]
fn a_merge_over_the_last_write_or_after_its_loss_warns_of_it() {
    let hall = hall(&[], &[&["set", "name:start", "angle=90"]]);
    hall.write(OUT, HALL);
    // `ours` was taken before the map's last write.
    assert_eq!(hall.run("set", &[OUT, "name:lamp", "light=300"]).code, 0);

    let output = merge(&hall, &[]);

    assert_eq!(output.code, 0, "{}", output.stderr);
    assert!(output.stderr.contains("Lost changes:"), "{}", output.stderr);
    assert!(output.stderr.contains("lamp"), "{}", output.stderr);
    assert_eq!(read_back(&hall), "", "said once");

    // The same where an editor put the map back first.
    assert_eq!(hall.run("set", &[OUT, "name:lamp", "light=300"]).code, 0);
    hall.write(OUT, HALL);
    let output = merge(&hall, &[]);
    assert!(output.stderr.contains("Lost changes:"), "{}", output.stderr);
}

#[test]
fn a_last_write_that_theirs_alone_holds_is_not_lost() {
    let hall = hall(&[&["set", "name:start", "angle=90"]], &[]);
    hall.write(OUT, HALL);
    assert_eq!(hall.run("set", &[OUT, "name:lamp", "light=300"]).code, 0);
    hall.write(INPUTS[2], &hall.read(OUT));

    let output = merge(&hall, &[]);

    assert_eq!((output.code, output.stderr.as_str()), (0, ""));
    assert_eq!(read_back(&hall), "");
}

// Regression: the record was held against each side alone, so a light that
// took a key from each read as lost while the file still held it.
#[test]
fn a_merge_run_again_loses_nothing_that_it_put_together_from_both_sides() {
    let hall = hall(
        &[
            &["set", "name:lamp", "light=300"],
            &["set", "name:start", "angle=45"],
        ],
        &[
            &["set", "name:lamp", "label=sun"],
            &["set", "name:start", "angle=90"],
        ],
    );
    let output = merge(&hall, &["--prefer", "ours"]);
    assert_eq!((output.code, output.stderr.as_str()), (0, ""));

    let again = merge(&hall, &["--prefer", "ours"]);
    assert!(again.stdout.contains("Nothing changed"), "{}", again.stdout);
    assert_eq!(again.stderr, "");
    // A refusal writes nothing, and the file holds it still.
    let refused = merge(&hall, &[]);
    assert_eq!(refused.code, 1);
    assert!(!refused.stderr.contains("Lost"), "{}", refused.stderr);

    // Put back from before the merge, it is lost until a merge writes it.
    hall.write(OUT, HALL);
    let refused = merge(&hall, &[]);
    assert!(refused.stderr.contains("Lost changes:"));
    assert_eq!(merge(&hall, &["--prefer", "ours"]).stderr, "");
}

#[test]
fn a_save_of_the_map_from_before_the_merge_loses_what_the_merge_brought() {
    let hall = hall(
        &[&["set", "name:lamp", "light=300"]],
        &[&["set", "name:start", "angle=90"]],
    );
    let ours = hall.read(INPUTS[1]);
    hall.write(OUT, &ours);
    assert_eq!(merge(&hall, &[]).code, 0);

    hall.write(OUT, &ours);

    let said = read_back(&hall);
    assert!(said.contains("start"), "{said}");
    assert!(!said.contains("lamp"), "{said}");
}

#[test]
fn a_newly_locked_region_holds_whatever_side_is_preferred() {
    let hall = hall(
        &[],
        &[
            &["set", "name:lamp", "light=400"],
            &["set", "name:start", "angle=90"],
        ],
    );
    let den = entity(
        3,
        &[
            ("classname", "map_region"),
            ("name", "den"),
            ("locked", "1"),
        ],
        &[plain([150.0, -50.0, 0.0], [250.0, 50.0, 64.0])],
    );
    hall.write(INPUTS[1], &format!("{HALL}{den}"));

    for flags in [&[][..], &["--prefer", "ours"], &["--prefer", "theirs"]] {
        let output = merge(&hall, flags);
        assert_eq!(output.code, 1, "{flags:?}");
        assert!(output.stderr.contains("den"), "{}", output.stderr);
        assert!(output.stderr.contains("--force-lock"), "{}", output.stderr);
        // What a copy of ours would drop, here too.
        let (_, rest) = output.stderr.split_once("lacks it").expect("the rest");
        assert!(rest.contains("angle"), "{}", output.stderr);
        assert!(!hall.path(OUT).exists());
    }

    let output = merge(&hall, &["--force-lock"]);

    assert_eq!(output.code, 0, "{}", output.stderr);
    assert!(
        output.stderr.contains("written over a lock"),
        "{}",
        output.stderr
    );
    assert!(hall.read(OUT).contains("\"light\" \"400\""));
    let words = [&INPUTS[..], &["-o", "maps/more.map", "--force-lock"]].concat();
    let (_, json) = hall.json("merge", &words);
    assert!(json["warnings"].to_string().contains("den"), "{json}");
}
