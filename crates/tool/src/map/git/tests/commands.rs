//! The git commands a message names, as the current folder takes them.
//!
//! See: context/lib/testing_guide.md

use std::path::Path;

use super::KEEP;
use super::bench::{Bench, no_repository};
use crate::map::git::runner::command_from;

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
        let line = command_from(Some(&current), &root, "add", &[KEEP]);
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
        let line = command_from(current.as_deref(), &root, "add", &[KEEP]);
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
