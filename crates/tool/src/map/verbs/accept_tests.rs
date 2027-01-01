//! `accept`: what it prints and drops after a revert, and what it keeps.
//!
//! See: context/lib/testing_guide.md

use super::accept::accept_while;
use super::args::Args;
use super::edit::Seams;
use super::edit::tests::{Bench, Fixed, json};
use crate::map::editor::Detection;
use crate::map::output::Output;
use crate::map::test_maps::{entity, map, plain, worldspawn};

const WARNS: &str = "the last write by postretro map is missing or reverted";

fn lit(strength: &str) -> String {
    let keys = [
        ("classname", "light"),
        ("origin", "0 0 128"),
        ("light", strength),
        ("_falloff_range", "256"),
    ];
    map(&[
        worldspawn(&[plain([0.0; 3], [64.0; 3])]),
        entity(1, &keys, &[]),
    ])
}

fn ok(output: &Output) {
    assert_eq!(output.code, 0, "{output:?}");
}

fn set(bench: &Bench, strength: &str) {
    ok(&bench.run("set", &["class:light", &format!("light={strength}")]));
}

/// Whether a read of the map warns of a lost write.
fn warns(bench: &Bench) -> bool {
    let output = bench.run("ls", &[]);
    ok(&output);
    output.stderr.contains("missing or reverted")
}

/// `accept` of each of `files`, in the bench's folder.
fn accept(bench: &Bench, files: &[&str]) -> Output {
    let paths = files.iter().map(|file| match file.starts_with("--") {
        true => file.to_string(),
        false => bench.folder().join(file).display().to_string(),
    });
    bench.run_words("accept", &paths.collect::<Vec<_>>())
}

#[test]
fn accept_after_a_revert_prints_what_was_lost_and_ends_the_warning() {
    let before = lit("100");
    let bench = Bench::new(&before);
    set(&bench, "200");
    bench.replace(&before);

    let read = bench.run("ls", &[]);
    assert!(read.stderr.contains(WARNS), "{read:?}");
    let command = format!("`postretro map accept {}`", bench.path);
    assert!(read.stderr.contains(&command), "{read:?}");
    // A read settles nothing.
    assert!(warns(&bench));

    let output = bench.run("accept", &[]);
    ok(&output);
    let says = format!("{}: {WARNS}", bench.path);
    assert!(output.stdout.starts_with(&says), "{output:?}");
    assert!(
        output.stdout.contains("\n  changed: light@0,0,128\n"),
        "{output:?}"
    );
    assert!(output.stdout.contains("\nAccepted; "), "{output:?}");
    assert_eq!(output.stderr, "");
    assert_eq!(bench.text(), before, "accept writes no map");
    assert!(!warns(&bench));

    // The next edit is watched again.
    set(&bench, "300");
    assert!(!warns(&bench));
    bench.replace(&before);
    assert!(warns(&bench));
}

#[test]
fn accept_with_nothing_lost_keeps_the_record() {
    let before = lit("100");
    let bench = Bench::new(&before);
    set(&bench, "200");
    let edited = bench.text();

    let output = bench.run("accept", &[]);
    ok(&output);
    assert!(output.stdout.contains("nothing is lost"), "{output:?}");
    assert_eq!(bench.text(), edited);

    bench.replace(&before);
    assert!(warns(&bench), "the record still guards the write");
}

#[test]
fn accept_with_no_record_says_so() {
    let bench = Bench::new(&lit("100"));
    for _ in 0..2 {
        let output = bench.run("accept", &[]);
        ok(&output);
        let says = "no write by postretro map is on record here";
        assert!(output.stdout.contains(says), "{output:?}");
    }
    assert_eq!(bench.text(), lit("100"));
}

/// Three files beside each other, each edited: the bench's own, another map,
/// and a prefab. The first and the last are then reverted.
fn three() -> Bench {
    let before = lit("100");
    let bench = Bench::new(&before);
    std::fs::create_dir(bench.folder().join("prefabs")).expect("a folder");
    set(&bench, "200");
    for file in ["other.map", "prefabs/lamp.map"] {
        let path = bench.folder().join(file);
        std::fs::write(&path, &before).expect("writes");
        let words = [&path.display().to_string(), "class:light", "light=200"];
        ok(&bench.run_words("set", &words.map(str::to_string)));
    }
    bench.replace(&before);
    std::fs::write(bench.folder().join("prefabs/lamp.map"), &before).expect("writes");
    bench
}

fn outcomes(output: &Output) -> Vec<String> {
    let object = json(output);
    let files = object["files"].as_array().expect("files").iter();
    files
        .map(|file| file["outcome"].as_str().expect("an outcome").to_string())
        .collect()
}

#[test]
fn accept_settles_each_file_on_its_own() {
    let bench = three();
    let files = ["test.map", "other.map", "prefabs/lamp.map", "--json"];
    let output = accept(&bench, &files);
    ok(&output);
    assert_eq!(
        outcomes(&output),
        ["accepted", "nothing_lost", "accepted"],
        "{output:?}"
    );
    let first = &json(&output)["files"][0];
    assert_eq!(first["file"], bench.path.as_str());
    assert_eq!(first["lost"][0]["change"], "changed");
    assert_eq!(first["lost"][0]["descriptor"], "light@0,0,128");
    let message = first["message"].as_str().expect("a message");
    assert!(message.starts_with(WARNS), "{message}");
    // What was settled has no record now; what stood still has its own.
    assert_eq!(
        outcomes(&accept(&bench, &files)),
        ["no_record", "nothing_lost", "no_record"]
    );
}

#[test]
fn accept_of_one_map_leaves_the_others_as_they_are() {
    let bench = three();
    ok(&accept(&bench, &["test.map"]));
    let rest = accept(&bench, &["prefabs/lamp.map", "--json"]);
    assert_eq!(outcomes(&rest), ["accepted"]);
}

#[test]
fn accept_takes_a_directory() {
    let bench = three();
    let output = accept(&bench, &["", "test.map", "--json"]);
    ok(&output);
    let mut settled = outcomes(&output);
    settled.sort();
    // Every map under it, each once.
    assert_eq!(settled, ["accepted", "accepted", "nothing_lost"]);
}

#[test]
fn accept_drops_no_record_when_a_map_cannot_be_read() {
    let bench = three();
    std::fs::write(bench.folder().join("broken.map"), "{ not a map").expect("writes");
    for missing in ["broken.map", "gone.map"] {
        let output = accept(&bench, &["test.map", missing]);
        assert_eq!(output.code, 2, "{output:?}");
        assert!(output.stderr.contains(missing), "{output:?}");
    }
    let output = bench.run_words("accept", &[]);
    assert_eq!(output.code, 2, "{output:?}");
    assert!(warns(&bench), "the first map's record stands");
}

#[test]
fn accept_is_no_line_of_a_recipe() {
    let before = lit("100");
    let bench = Bench::new(&before);
    let output = bench.apply("set class:light light=200\naccept\n", &[]);
    assert_eq!(output.code, 1, "{output:?}");
    let says = "`accept` is no line of a recipe";
    assert!(output.stderr.contains(says), "{output:?}");
    assert_eq!(bench.text(), before);
}

#[test]
fn a_loss_in_an_edits_json_names_accept_too() {
    let before = lit("100");
    let bench = Bench::new(&before);
    set(&bench, "200");
    bench.replace(&before);
    let output = bench.run("set", &["class:light", "light=300", "--json"]);
    ok(&output);
    let warnings = json(&output)["warnings"].to_string();
    assert!(warnings.contains("postretro map accept"), "{warnings}");
}

/// `accept` of the bench's map, `meanwhile` run between its judging the map
/// and its dropping the record.
fn accept_while_another(bench: &Bench, meanwhile: &mut dyn FnMut()) -> Output {
    let args = Args {
        positionals: vec![bench.path.clone()],
        json: true,
        ..Args::default()
    };
    let seams = Seams {
        cache: Some(bench.cache()),
        detector: &Fixed(Detection::NotRunning),
        prl_build: None,
        stops: Default::default(),
    };
    match accept_while(&args, &seams, &mut |_| meanwhile()) {
        Ok(output) => output,
        Err(refusal) => refusal.output(true),
    }
}

#[test]
fn accept_keeps_the_record_of_an_edit_written_meanwhile() {
    let before = lit("100");
    let bench = Bench::new(&before);
    set(&bench, "200");
    bench.replace(&before);

    let output = accept_while_another(&bench, &mut || set(&bench, "300"));
    ok(&output);
    assert_eq!(outcomes(&output), ["nothing_lost"], "{output:?}");
    bench.replace(&before);
    assert!(warns(&bench), "the other run's edit is still watched");
}

#[test]
fn accept_fails_and_keeps_the_record_of_a_map_that_keeps_changing() {
    let before = lit("100");
    let bench = Bench::new(&before);
    set(&bench, "200");
    bench.replace(&before);

    let mut strength = 100;
    let output = accept_while_another(&bench, &mut || {
        strength += 1;
        bench.replace(&lit(&strength.to_string()));
    });
    assert_eq!(output.code, 1, "{output:?}");
    assert_eq!(outcomes(&output), ["failed"]);
    assert!(output.stdout.contains("its record stays"), "{output:?}");
    assert!(warns(&bench));
}

#[test]
fn accept_reads_a_broken_record_as_none() {
    let before = lit("100");
    let bench = Bench::new(&before);
    set(&bench, "200");
    bench.replace(&before);
    let records = std::fs::read_dir(bench.cache().join("map-writes")).expect("records");
    for record in records {
        std::fs::write(record.expect("a record").path(), "{ not a record").expect("writes");
    }
    let output = accept(&bench, &["test.map", "--json"]);
    ok(&output);
    assert_eq!(outcomes(&output), ["no_record"]);
    assert!(!warns(&bench));
}
