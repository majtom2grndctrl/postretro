//! The three-file form: what it takes, writes, refuses and prints.

use super::bench::{HALL, INPUTS, OUT, applied, edited, from, hall, merge};

#[test]
fn both_sides_edits_land_in_a_new_file_and_the_inputs_stay() {
    let hall = hall(
        &[&["set", "name:lamp", "light=300"]],
        &[&["set", "name:start", "angle=90"]],
    );
    let inputs = INPUTS.map(|file| hall.read(file));

    let output = merge(&hall, &[]);

    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(output.stderr, "");
    let both = edited(
        &hall,
        HALL,
        &[
            &["set", "name:lamp", "light=300"],
            &["set", "name:start", "angle=90"],
        ],
    );
    assert_eq!(hall.read(OUT), both);
    assert_eq!(INPUTS.map(|file| hall.read(file)), inputs);
    // It lists what changed from ours, not what ours has.
    assert!(output.stdout.contains("name:start"), "{}", output.stdout);
    assert!(!output.stdout.contains("300"), "{}", output.stdout);
    assert!(output.stdout.contains("Wrote "), "{}", output.stdout);
}

#[test]
fn out_may_be_an_input_and_a_second_run_changes_no_byte() {
    let hall = hall(
        &[&["set", "name:lamp", "light=300"]],
        &[&["set", "name:start", "angle=90"]],
    );
    let run = || hall.run("merge", &[&INPUTS[..], &["-o", INPUTS[1]]].concat());

    assert_eq!(run().code, 0);
    let merged = hall.read(INPUTS[1]);
    let again = run();

    assert_eq!(again.code, 0, "{}", again.stderr);
    assert!(again.stdout.contains("Nothing changed"), "{}", again.stdout);
    assert_eq!(hall.read(INPUTS[1]), merged);
    assert!(merged.contains("\"angle\" \"90\"") && merged.contains("\"light\" \"300\""));
}

#[test]
fn a_conflict_writes_nothing_and_lists_both_sides_the_rest_and_the_ways_on() {
    let hall = hall(
        &[&["set", "name:lamp", "light=300"]],
        &[
            &["set", "name:lamp", "light=400"],
            &["set", "name:start", "angle=90"],
        ],
    );

    let output = merge(&hall, &[]);

    assert_eq!(output.code, 1);
    assert_eq!(output.stdout, "");
    assert!(!hall.path(OUT).exists());
    let said = &output.stderr;
    assert!(said.contains("nothing written: 1 conflict"), "{said}");
    assert!(said.contains("ours has `300`, theirs `400`"), "{said}");
    // What theirs changed besides, which a copy of ours lacks.
    let (_, rest) = said.split_once("lacks it").expect("what ours lacks");
    assert!(rest.contains("angle"), "{said}");
    for way in ["--prefer ours", "--prefer theirs"] {
        let command = format!("-o {} {way}`", hall.path(OUT).display());
        assert!(said.contains(&command), "{said}");
    }

    let (code, json) = {
        let words = [&INPUTS[..], &["-o", OUT]].concat();
        hall.json("merge", &words)
    };
    assert_eq!(code, 1);
    assert_eq!(json["error"]["kind"], "refused");
    assert_eq!(json["conflicts"].as_array().map(Vec::len), Some(1));
    let did = |side: &str| json["conflicts"][0][side]["changed"].to_string();
    assert!(did("ours").contains("300") && did("theirs").contains("400"));
    assert!(json["lacking"]["changed"].to_string().contains("angle"));
}

#[test]
fn prefer_settles_each_conflict_by_one_side_and_lists_what_it_dropped() {
    let hall = hall(
        &[&["set", "name:lamp", "light=300"]],
        &[
            &["set", "name:lamp", "light=400"],
            &["set", "name:start", "angle=90"],
        ],
    );

    for (side, light) in [("ours", "300"), ("theirs", "400")] {
        let output = merge(&hall, &["--prefer", side]);

        assert_eq!(output.code, 0, "{}", output.stderr);
        let wanted = edited(
            &hall,
            HALL,
            &[
                &["set", "name:lamp", &format!("light={light}")],
                &["set", "name:start", "angle=90"],
            ],
        );
        assert_eq!(hall.read(OUT), wanted);
        let (_, settled) = output
            .stdout
            .split_once("settled by")
            .expect("what was dropped");
        assert!(
            settled.contains("300") && settled.contains("400"),
            "{settled}"
        );
    }
}

#[test]
fn where_one_side_alone_changed_it_is_written_as_it_stands() {
    let hall = hall(&[], &[]);
    // Spaces and a comment that no edit of the tool would leave.
    let theirs = HALL.replace("\"200\"", "\"250\"") + "// kept by hand  \n";
    hall.write(INPUTS[2], &theirs);

    let output = merge(&hall, &[]);

    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(hall.read(OUT), theirs);

    hall.write(INPUTS[2], HALL);
    hall.write(INPUTS[1], &theirs);
    let output = merge(&hall, &[]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert!(
        output.stdout.contains("Nothing changed"),
        "{}",
        output.stdout
    );
    assert_eq!(hall.read(OUT), theirs);
}

#[test]
fn lines_end_as_those_of_ours_do() {
    let crlf = |text: &str| text.replace('\n', "\r\n");
    let light: &[&[&str]] = &[&["set", "name:lamp", "light=300"]];
    let angle: &[&[&str]] = &[&["set", "name:start", "angle=90"]];
    for (ours, theirs) in [(light, &[][..]), (&[], angle), (light, angle)] {
        let hall = hall(ours, theirs);
        let plain = merge(&hall, &[]);
        assert_eq!(plain.code, 0, "{}", plain.stderr);
        let wanted = crlf(&hall.read(OUT));
        hall.write(INPUTS[1], &crlf(&hall.read(INPUTS[1])));

        let output = merge(&hall, &[]);

        assert_eq!(output.code, 0, "{}", output.stderr);
        assert_eq!(hall.read(OUT), wanted);
    }
}

#[test]
fn two_sides_that_are_alike_are_one() {
    let light: &[&[&str]] = &[&["set", "name:lamp", "light=300"]];
    let hall = hall(light, light);

    let output = merge(&hall, &[]);

    assert_eq!((output.code, output.stderr.as_str()), (0, ""));
    assert_eq!(hall.read(OUT), hall.read(INPUTS[1]));
}

#[test]
fn the_inputs_may_stand_in_no_project() {
    let hall = hall(
        &[&["set", "name:lamp", "light=300"]],
        &[&["set", "name:start", "angle=90"]],
    );
    assert_eq!(merge(&hall, &[]).code, 0);
    let elsewhere = tempfile::tempdir().expect("a temp dir");
    let away = ["base", "ours", "theirs"].map(|name| {
        let path = elsewhere.path().join(format!("{name} of hall.map"));
        path.display().to_string()
    });
    for (file, path) in INPUTS.iter().zip(&away) {
        std::fs::copy(hall.path(file), path).expect("copies");
    }

    let words = [
        &away.each_ref().map(String::as_str)[..],
        &["-o", "maps/more.map"],
    ]
    .concat();
    let output = hall.run("merge", &words);

    assert_eq!((output.code, output.stderr.as_str()), (0, ""));
    assert_eq!(hall.read("maps/more.map"), hall.read(OUT));
}

#[test]
fn a_map_of_groups_from_both_sides_passes_check() {
    let group = |name: &str, x: i32| {
        [
            format!("g = group --name {name}"),
            format!("add light --origin {x},0,96 light=90 _falloff_range=256 --into @g"),
            "clone @g --linked --by 0,64,0".to_string(),
        ]
    };
    let [ours, theirs] = [group("sconce", 400), group("torch", 600)];
    let hall = from(
        &applied(HALL, &["l = layer --name upper"]),
        &ours.each_ref().map(String::as_str),
        &theirs.each_ref().map(String::as_str),
    );

    assert_eq!(merge(&hall, &[]).code, 0);

    // What `check` finds in the merge, it finds in a side: none of it is of
    // ids, links or containers.
    let findings = |file: &str| {
        let (_, json) = hall.json("check", &[file]);
        let held = json["findings"].as_array().cloned().expect("findings");
        held.iter()
            .map(|finding| finding["rule"].to_string())
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(findings(OUT), findings(INPUTS[1]));
}

#[test]
fn a_group_and_a_layer_of_one_id_refuse() {
    let hall = hall(&[], &[]);
    let container = |kind: &str| {
        format!(
            "{{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_{kind}\"\n\"_tb_name\" \
             \"{kind}\"\n\"_tb_id\" \"7\"\n}}\n"
        )
    };
    let shared = format!("{HALL}{}{}", container("layer"), container("group"));
    for side in [1, 2] {
        for (at, file) in INPUTS.iter().enumerate() {
            hall.write(file, if at == side { &shared } else { HALL });
        }

        let output = merge(&hall, &[]);

        assert_eq!(output.code, 1, "{}", output.stderr);
        assert!(
            output.stderr.contains("share the id 7"),
            "{}",
            output.stderr
        );
        assert!(!hall.path(OUT).exists());
    }
}

#[test]
fn a_side_whose_groups_share_an_id_refuses_even_over_the_bytes_of_the_base() {
    let hall = hall(&[], &[]);
    let group = |name: &str| {
        format!(
            "{{\n\"classname\" \"func_group\"\n\"_tb_type\" \"_tb_group\"\n\"_tb_name\" \
             \"{name}\"\n\"_tb_id\" \"7\"\n}}\n"
        )
    };
    let shared = format!("{HALL}{}{}", group("arch"), group("sconce"));
    for side in [1, 2] {
        for (at, file) in INPUTS.iter().enumerate() {
            hall.write(file, if at == side { &shared } else { HALL });
        }

        let output = merge(&hall, &[]);

        assert_eq!(output.code, 1, "{}", output.stderr);
        assert!(
            output.stderr.contains("share the id 7"),
            "{}",
            output.stderr
        );
        assert!(output.stderr.contains("`check`"), "{}", output.stderr);
        assert!(!hall.path(OUT).exists());
    }

    // Two mended sides over such a base merge.
    hall.write(INPUTS[0], &shared);
    hall.write(
        INPUTS[1],
        &edited(&hall, HALL, &[&["set", "name:lamp", "light=300"]]),
    );
    hall.write(
        INPUTS[2],
        &edited(&hall, HALL, &[&["set", "name:start", "angle=90"]]),
    );
    let output = merge(&hall, &[]);
    assert_eq!(output.code, 0, "{}", output.stderr);
}

#[test]
fn an_empty_side_is_malformed() {
    for side in [1, 2] {
        let hall = hall(&[], &[]);
        hall.write(INPUTS[side], "");

        let output = merge(&hall, &[]);

        assert_eq!(output.code, 2, "{}", output.stderr);
        assert!(output.stderr.contains("not a map"), "{}", output.stderr);
        assert!(!hall.path(OUT).exists());
    }
}

#[test]
fn words_that_name_no_merge_say_what_it_takes() {
    let hall = hall(&[], &[]);
    let three = INPUTS.to_vec();
    for (words, said) in [
        (three.clone(), "-o is missing"),
        ([&INPUTS[..2], &["-o", OUT]].concat(), "three files"),
        (
            [&INPUTS[..], &["-o", "maps/hall.txt"]].concat(),
            "ends in `.map`",
        ),
        (
            [&INPUTS[..], &["-o", OUT, "--prefer", "mine"]].concat(),
            "ours or theirs",
        ),
        (
            [&INPUTS[..], &["-o", "maps/none/hall.map"]].concat(),
            "no folder",
        ),
    ] {
        let output = hall.run("merge", &words);
        assert_eq!(output.code, 2, "{words:?}");
        assert!(output.stderr.contains(said), "{words:?}: {}", output.stderr);
    }
}

/// A map of [`hall`] as the Standard format writes it.
pub(super) fn standard(text: &str) -> String {
    let face = |line: &str| match line.split_once(" [ ") {
        Some((start, _)) => format!("{start} 0 0 0 1 1\n"),
        None => format!("{line}\n"),
    };
    let lines = text.lines().filter(|line| !line.contains("mapversion"));
    lines
        .map(face)
        .collect::<String>()
        .replace("Valve", "Standard")
}

// Regression: the result held faces of both formats under one header.
#[test]
fn versions_in_two_formats_are_refused_naming_which_is_in_which() {
    let sides = hall(
        &[&["set", "name:lamp", "light=300"]],
        &[&["set", "name:start", "angle=90"]],
    );
    let [base, ours, theirs] = INPUTS.map(|file| sides.read(file));
    let in_format = |version: &str, format: &str| format!("({version}) is in format {format}");
    // Which of the three is in the Standard format.
    for apart in [
        [false, false, true],
        [false, true, false],
        [true, false, false],
    ] {
        for swapped in [false, true] {
            let texts = [&base, &ours, &theirs];
            for (at, file) in INPUTS.iter().enumerate() {
                let text = match apart[at] == swapped {
                    true => texts[at].clone(),
                    false => standard(texts[at]),
                };
                sides.write(file, &text);
            }
            let output = merge(&sides, &[]);
            assert_eq!(output.code, 1, "{}", output.stdout);
            assert!(!sides.path(OUT).exists());
            let alone = apart.iter().position(|&one| one).expect("one of them");
            let file = sides.path(INPUTS[alone]).display().to_string();
            let format = if swapped { "Valve" } else { "Standard" };
            for said in [&*in_format(&file, format), "are in format", "TrenchBroom"] {
                assert!(output.stderr.contains(said), "{said}: {}", output.stderr);
            }
        }
    }

    // One that stands as it is stays whole, in its own format.
    sides.write(INPUTS[0], &base);
    sides.write(INPUTS[1], &base);
    sides.write(INPUTS[2], &standard(&theirs));
    let output = merge(&sides, &[]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    assert_eq!(sides.read(OUT), standard(&theirs));
    // All three in the other format merge.
    for (file, text) in INPUTS.iter().zip([&base, &ours, &theirs]) {
        sides.write(file, &standard(text));
    }
    let output = merge(&sides, &[]);
    assert_eq!(output.code, 0, "{}", output.stderr);
    let both = edited(
        &sides,
        &standard(&ours),
        &[&["set", "name:start", "angle=90"]],
    );
    assert_eq!(sides.read(OUT), both);
}
