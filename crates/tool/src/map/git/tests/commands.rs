//! The git commands a message names, as the current folder takes them.
//!
//! See: context/lib/testing_guide.md

use std::path::Path;

use super::KEEP;
use super::bench::{Bench, no_repository};
use crate::map::git::runner::{Step, command_from};

#[test]
fn a_command_gives_the_map_from_the_current_folder_of_its_work_tree() {
    let bench = Bench::new();
    bench.save(KEEP, "", "a map");
    bench.write("mod/scripts/door.ts", "");
    let root = std::fs::canonicalize(bench.root()).expect("a real path");
    for (folder, path) in [
        ("", "'mod/maps/keep hall.map'"),
        ("mod", "'maps/keep hall.map'"),
        ("mod/maps", "'keep hall.map'"),
        ("mod/scripts", "'../maps/keep hall.map'"),
    ] {
        let current = if folder.is_empty() {
            root.clone()
        } else {
            std::fs::canonicalize(bench.path(folder)).expect("a real path")
        };
        let line = command_from(Some(&current), &root, Step::Add, &[KEEP]);
        assert_eq!(line, format!("git add -- {path}"));
        #[cfg(unix)]
        {
            bench.write(KEEP, folder);
            bench.write(KEEP, &format!("changed in {folder}"));
            super::bench::shell(&bench, &current, &line);
            assert_eq!(bench.git(&["diff", "--name-only"]), "", "{line}");
        }
    }
}

#[test]
fn a_command_names_the_repository_from_a_folder_outside_it() {
    let bench = Bench::new();
    bench.save(KEEP, "", "a map");
    // A repository inside the work tree is another one.
    bench.write("nested/note.txt", "");
    let nested = bench.path("nested");
    bench.git(&["init", "-q", nested.to_str().expect("a UTF-8 path")]);
    let (outside, root) = (no_repository(), bench.root());
    let root = std::fs::canonicalize(root).expect("a real path");
    let places: [Option<&Path>; 3] = [None, Some(outside.path()), Some(&nested)];
    for current in places {
        let current = current.map(|folder| std::fs::canonicalize(folder).expect("a real path"));
        let line = command_from(current.as_deref(), &root, Step::Add, &[KEEP]);
        assert!(line.starts_with("git -C "), "{line}");
        #[cfg(unix)]
        {
            bench.write(KEEP, &format!("{current:?}"));
            let from = current.as_deref().unwrap_or(outside.path());
            super::bench::shell(&bench, from, &line);
            assert_eq!(bench.git(&["diff", "--name-only"]), "", "{line}");
        }
    }
}

// Regression: git took the map's name for a pattern, and staged another map
// whose other side was then lost.
#[cfg(unix)]
#[test]
fn a_command_over_a_name_that_reads_as_a_pattern_touches_that_map_alone() {
    for (name, like) in [
        ("maps/keep[1].map", "maps/keep1.map"),
        ("maps/keep*.map", "maps/keep1.map"),
        ("maps/keep?.map", "maps/keep1.map"),
        (r"maps/keep\1.map", "maps/keep1.map"),
        (":(glob)*.map", "keep.map"),
    ] {
        let bench = Bench::new();
        let root = std::fs::canonicalize(bench.root()).expect("a real path");
        let save = |text: &str| {
            bench.write(name, text);
            bench.save(like, text, text);
        };
        save("the base");
        bench.branch("wing", "main");
        save("theirs");
        bench.checkout("main");
        save("ours");
        bench.stops(&["merge", "wing"]);
        let open = || {
            let listed = bench.git(&["-c", "core.quotePath=false", "ls-files", "-z", "-u"]);
            let paths = listed.split('\0').filter_map(|line| line.split_once('\t'));
            let paths: std::collections::BTreeSet<_> =
                paths.map(|(_, path)| path.to_string()).collect();
            paths
        };
        let run = |step: Step| {
            let line = command_from(Some(&root), &root, step, &[name]);
            super::bench::shell(&bench, &root, &line);
        };
        assert_eq!(open().len(), 2);

        for map in [name, like] {
            bench.write(map, "merged");
        }
        run(Step::TakeOurs);
        assert_eq!((&*bench.read(name), &*bench.read(like)), ("ours", "merged"));
        run(Step::Add);
        assert_eq!(open(), [like.to_string()].into(), "{name}");
        run(Step::Reopen);
        assert_eq!(open().len(), 2, "{name}");
        run(Step::Remove);
        assert_eq!(open(), [like.to_string()].into(), "{name}");
        assert!(bench.path(like).exists(), "{name}");
    }
}

#[cfg(unix)]
#[test]
fn a_command_over_a_name_that_starts_like_a_flag_reads_it_as_a_name() {
    let bench = Bench::new();
    let name = "-keep.map";
    bench.stop(super::bench::Way::Merge, name, ["base", "ours", "theirs"]);
    let root = std::fs::canonicalize(bench.root()).expect("a real path");
    for (step, open) in [
        (Step::TakeOurs, true),
        (Step::Add, false),
        (Step::Reopen, true),
        (Step::Remove, false),
    ] {
        let line = command_from(Some(&root), &root, step, &[name]);
        super::bench::shell(&bench, &root, &line);
        let listed = bench.git(&["ls-files", "--unmerged"]);
        assert_eq!(!listed.is_empty(), open, "{line}");
    }
}
