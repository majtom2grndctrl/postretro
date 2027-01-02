//! The guide's commands on merging branches, over a merge git stopped.
//!
//! See: context/lib/build_pipeline.md §Merge

use super::prefabs::told;
use super::{Project, guide_commands, guide_path, run, words};
use crate::map::git::tests::bench::{Bench, Way};
use crate::map::output::Output;
use crate::map::query::diff::tests::fixtures::{cube, ent, group, light, map, ws};

const CRYPT: &str = "maps/crypt.map";

/// A door of this speed, and a lamp where asked.
fn crypt(speed: &str, lamp: bool) -> String {
    let door = [
        ("classname", "kinematic_mover"),
        ("name", "crypt_door"),
        ("speed", speed),
    ];
    let mut entities = vec![
        ws(&[cube([0.0; 3], 64.0)]),
        ent(&door, &[cube([128.0, 0.0, 0.0], 64.0)]),
    ];
    if lamp {
        let keys = [("light", "200"), ("_falloff_range", "256")];
        entities.push(light([96.0, 32.0, 96.0], &keys));
    }
    map(&entities)
}

/// Have git stop over `file` of `project`, a path in the mod's folder, its
/// repository that folder.
pub(super) fn stop(project: &Project, file: &str, versions: [&str; 3]) {
    let bench = Bench::new();
    bench.stop(Way::Merge, file, versions);
    copy(&bench.root(), &project.mod_root());
}

/// The merge the guide's commands finish, and the three versions it takes
/// out of git.
pub(super) fn stop_over_the_crypt(project: &Project) {
    let versions = [crypt("64", false), crypt("48", false), crypt("96", true)];
    stop(project, CRYPT, versions.each_ref().map(String::as_str));
    // The bad merge the guide mends kept `ours`, and had no conflict.
    let [base, _, theirs] = versions;
    for (folder, text) in [
        ("base", &base),
        ("theirs", &theirs),
        ("base3", &base),
        ("theirs3", &base),
        ("bad", &base),
    ] {
        let path = project.mod_root().join("..").join(folder).join(CRYPT);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        std::fs::write(path, text).expect("a file writes");
    }
    // Where git merges again, as the guide has it over several common commits.
    let world = "\"classname\" \"worldspawn\"";
    let ours = base.replacen(world, &format!("{world}\n\"message\" \"crypt\""), 1);
    let bench = Bench::new();
    bench.stop(Way::Merge, CRYPT, [&base, &ours, &theirs]);
    copy(&bench.root(), &project.mod_root().join("../ours"));
}

pub(super) fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("a folder reads") {
        let entry = entry.expect("an entry");
        let to = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).expect("a file copies");
        }
    }
}

#[test]
fn the_guides_merge_takes_the_speed_set_and_the_lamp_of_the_other_branch() {
    let project = Project::new();
    stop_over_the_crypt(&project);
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let commands = guide_commands(&guide).into_iter();
    for (_, command, status) in commands.filter(|(_, words, _)| words[1] == CRYPT) {
        told(&project, &command, status);
    }
    let get = |line: &str| told(&project, &words(line), 0).trim().to_string();
    assert_eq!(get(&format!("get {CRYPT} name:crypt_door speed")), "96");
    assert_eq!(get(&format!("get {CRYPT} class:light light")), "200");
}

/// The guide's part on merging.
fn section() -> String {
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let (_, section) = guide.split_once("\n## Merging branches\n").expect("it");
    section.split("\n## ").next().expect("a part").to_string()
}

/// A crypt with a lamp of this brightness, and groups on id 1, one where
/// each side puts it, so that git merges them as text.
fn tomb(lamp: &str, first: Option<&str>, last: Option<&str>) -> String {
    let sconce = |name: Option<&str>, x: f64| {
        let held = name.map(|name| {
            let keys = [("light", "90"), ("_tb_group", "1")];
            [
                group("1", name, &[], &[cube([x, 0.0, 0.0], 16.0)]),
                light([x, 32.0, 32.0], &keys),
            ]
        });
        held.into_iter().flatten()
    };
    let keys = [("light", lamp), ("name", "lamp")];
    let mut entities = vec![ws(&[cube([0.0; 3], 64.0)])];
    entities.extend(sconce(first, 200.0));
    entities.push(ent(
        &[("classname", "player_spawn"), ("origin", "9 9 9")],
        &[],
    ));
    entities.push(light([96.0, 32.0, 96.0], &keys));
    entities.push(ent(&[("classname", "map_note"), ("origin", "8 8 8")], &[]));
    entities.extend(sconce(last, 400.0));
    map(&entities)
}

/// A repository with the guide followed in it.
struct Crypt {
    bench: Bench,
}

impl Crypt {
    /// One whose merges of maps are text.
    fn new() -> Self {
        Self::of(Bench::without_line())
    }

    fn of(bench: Bench) -> Self {
        bench.save(CRYPT, &tomb("200", None, None), "the base");
        Self { bench }
    }

    fn branch(&self, name: &str, text: &str) {
        self.bench.branch(name, "main");
        self.bench.save(CRYPT, text, name);
        self.bench.checkout("main");
    }

    /// One `postretro map` command, its paths from the top.
    fn run(&self, line: &str) -> Output {
        let at_top = |word: String| match ["maps/", "../"].iter().any(|top| word.starts_with(top)) {
            true => self.bench.root().join(word).display().to_string(),
            false => word,
        };
        let words: Vec<String> = words(line).into_iter().map(at_top).collect();
        run(&words)
    }

    /// [`Self::run`] to exit 0.
    #[track_caller]
    fn map(&self, line: &str) -> String {
        let output = self.run(line);
        assert_eq!(output.code, 0, "{line}: {}", output.stderr);
        output.stdout
    }

    /// The guide's block that holds `has`, run line by line; `commits` are
    /// the placeholders that stand for commits, and what each is.
    #[track_caller]
    fn follow(&self, has: &str, commits: &[(&str, &str)]) -> String {
        let section = section();
        let block = section.split("```").skip(1).step_by(2);
        let block = block
            .filter(|block| block.contains(has))
            .collect::<Vec<_>>();
        assert_eq!(block.len(), 1, "one block holds {has}");
        let mut printed = String::new();
        for line in block[0].lines().filter(|line| !line.is_empty()) {
            let line = line.replace("<the commit that printed>", printed.trim());
            let commits = commits.iter();
            let line = commits.fold(line, |line, (name, commit)| line.replace(name, commit));
            printed = match line.strip_prefix("git ") {
                Some(git) => {
                    let words = words(&git.replace('"', "'"));
                    let words: Vec<&str> = words.iter().map(String::as_str).collect();
                    self.bench.git(&words)
                }
                None => self.map(line.strip_prefix("postretro map ").expect("a command")),
            };
        }
        printed
    }

    /// The names of the map's groups, each with an id and a light of its own.
    fn groups(&self, file: &str) -> Vec<String> {
        let listed = self.map(&format!("ls {file} --json"));
        let listed: serde_json::Value = serde_json::from_str(&listed).expect("json");
        let groups = listed["files"][0]["groups"].as_array().expect("groups");
        let mut ids = std::collections::BTreeSet::new();
        let mut names = Vec::new();
        for group in groups {
            assert!(ids.insert(group["descriptor"].to_string()), "{listed}");
            assert_eq!(group["members"], 2, "{listed}");
            names.push(group["name"].as_str().expect("a name").to_string());
        }
        names.sort();
        names
    }

    fn lamp(&self, file: &str) -> String {
        let light = self.map(&format!("get {file} name:lamp light"));
        light.trim().to_string()
    }

    fn shares_an_id(&self) -> bool {
        let found = self.run(&format!("check {CRYPT}"));
        found.stdout.contains("shared-id")
    }
}

const MEND: &str = "../theirs \"<merge>^2\"";
const AFTER: &str = "../bad <merge>";
const MERGED: &str = "maps/merged.map";

#[test]
fn the_guides_mend_keeps_what_came_after_the_merge() {
    for still_shared in [true, false] {
        // Merged as text into a shared id, or one side's map taken whole.
        let crypt = Crypt::of(match still_shared {
            true => Bench::without_line(),
            false => Bench::new(),
        });
        let bench = &crypt.bench;
        crypt.branch("wing", &tomb("200", None, Some("torch")));
        bench.save(CRYPT, &tomb("200", Some("sconce"), None), "ours");
        bench.git(&["merge", "-q", "--no-edit", "-X", "ours", "wing"]);
        let bad = bench.git(&["rev-parse", "HEAD"]);
        let today = bench.read(CRYPT).replace("\"200\"", "\"250\"");
        bench.save(CRYPT, &today, "later");
        assert_eq!(crypt.shares_an_id(), still_shared);

        let commits = [("<merge>", &*bad)];
        crypt.follow(MEND, &commits);
        let listed = crypt.follow(AFTER, &commits);

        assert!(listed.contains("old: 200") && listed.contains("new: 250"));
        let again = format!("merge ../bad/{CRYPT} {MERGED} {CRYPT} -o {MERGED}");
        let output = crypt.run(&again);
        if still_shared {
            assert_eq!(output.code, 1, "{}", output.stderr);
            crypt.map(&format!("set {MERGED} name:lamp light=250"));
        }
        assert_eq!(output.code == 0, !still_shared, "{}", output.stderr);
        assert_eq!(crypt.lamp(MERGED), "250");
        assert_eq!(crypt.groups(MERGED), ["sconce", "torch"]);
    }
}

#[test]
fn the_guides_mend_of_a_merge_of_several_branches_keeps_the_work_of_each() {
    let crypt = Crypt::new();
    crypt.branch("one", &tomb("300", None, None));
    crypt.branch("two", &tomb("200", Some("sconce"), None));
    crypt.branch("three", &tomb("200", None, Some("torch")));
    crypt.bench.save("other.txt", "other", "other work");
    crypt
        .bench
        .git(&["merge", "-q", "--no-edit", "one", "two", "three"]);
    assert!(crypt.shares_an_id());

    crypt.follow(MEND, &[("<merge>", "HEAD")]);
    crypt.follow("../theirs3", &[("<merge>", "HEAD")]);
    // The fourth parent, as the guide says to go on.
    let next = section().contains("the fourth parent first, then the three before it");
    assert!(next);
    let parents = ["HEAD^4", "HEAD^1", "HEAD^2", "HEAD^3"];
    let base = crypt
        .bench
        .git(&[&["merge-base", "--all"][..], &parents].concat());
    let add = ["worktree", "add", "-q", "--detach"];
    for (folder, commit) in [("../theirs4", "HEAD^4"), ("../base4", &*base)] {
        crypt.bench.git(&[&add[..], &[folder, commit]].concat());
    }
    crypt.map(&format!(
        "merge ../base4/{CRYPT} {MERGED} ../theirs4/{CRYPT} -o {MERGED}"
    ));

    assert_eq!(crypt.groups(MERGED), ["sconce", "torch"]);
    assert_eq!(crypt.lamp(MERGED), "300");
}

/// Get the three commits that the guide's table names for a merge of another
/// kind, and merge them as it says.
fn mend_by(crypt: &Crypt, [ours, theirs, base]: [&str; 3]) {
    let from = [
        ("\"<merge>^1\"", ours),
        ("\"<merge>^2\"", theirs),
        ("<base>", base),
    ];
    for (folder, (_, commit)) in ["ours", "theirs", "base"].iter().zip(from) {
        let folder = format!("../{folder}");
        let add = ["worktree", "add", "-q", "--detach", &folder, commit];
        crypt.bench.git(&add);
    }
    crypt.map(&format!(
        "merge ../base/{CRYPT} ../ours/{CRYPT} ../theirs/{CRYPT} -o {MERGED}"
    ));
}

#[test]
fn the_guides_mend_of_a_squash_and_of_a_rebase_finds_the_commits_it_names() {
    for squash in [true, false] {
        let crypt = Crypt::new();
        let bench = &crypt.bench;
        crypt.branch("wing", &tomb("200", None, Some("torch")));
        bench.checkout("wing");
        let tip = bench.save(CRYPT, &tomb("300", None, Some("torch")), "more");
        bench.checkout("main");
        bench.save(CRYPT, &tomb("200", Some("sconce"), None), "ours");
        let (ours, theirs) = if squash {
            bench.git(&["merge", "-q", "--squash", "wing"]);
            bench.git(&["commit", "-q", "-F", ".git/SQUASH_MSG"]);
            bench.git(&["branch", "-q", "-D", "wing"]);
            let message = bench.git(&["log", "-1", "--format=%B"]);
            let named = message
                .lines()
                .find_map(|line| line.strip_prefix("commit "));
            ("HEAD^".to_string(), named.expect("a commit").to_string())
        } else {
            bench.checkout("wing");
            bench.git(&["rebase", "-q", "--apply", "main"]);
            let listed = bench.git(&["reflog", "wing", "--format=%H %gs"]);
            let before = listed.lines().nth(1).expect("the commit before");
            let (commit, _) = before.split_once(' ').expect("a hash");
            ("main".to_string(), commit.to_string())
        };
        assert!(theirs.starts_with(&tip), "{theirs}");
        assert!(crypt.shares_an_id());

        let base = bench.git(&["merge-base", "--all", &ours, &theirs]);
        mend_by(&crypt, [&ours, &theirs, &base]);

        assert_eq!(crypt.groups(MERGED), ["sconce", "torch"]);
        assert_eq!(crypt.lamp(MERGED), "300");
    }
}

// Regression: the one commit the guide took held a group that the other branch
// had since taken out, and the mend brought it back.
#[test]
fn the_guides_mend_of_branches_that_merged_each_other_goes_by_every_common_commit() {
    for late in ["main", "wing"] {
        let crypt = Crypt::of(Bench::new());
        let bench = &crypt.bench;
        let first = match late {
            "main" => "wing",
            _ => "main",
        };
        bench.branch("wing", "main");
        bench.checkout(first);
        bench.save(CRYPT, &tomb("200", Some("sconce"), None), "a sconce");
        bench.git(&["tag", "first"]);
        bench.checkout(late);
        bench.save(CRYPT, &tomb("300", None, None), "a brighter lamp");
        bench.git(&["tag", "late"]);
        for (branch, other) in [(late, "first"), (first, "late")] {
            bench.checkout(branch);
            bench.stops(&["merge", other]);
            bench.save(CRYPT, &tomb("300", Some("sconce"), None), "merged");
        }
        bench.checkout("wing");
        let since = bench.read(CRYPT).replace("9 9 9", "9 9 24");
        bench.save(CRYPT, &since, "a higher spawn");
        bench.checkout("main");
        bench.save(CRYPT, &tomb("300", None, None), "no sconce");
        bench.stops(&["merge", "wing"]);
        bench.save(CRYPT, &bench.read(CRYPT), "merged too early");

        let printed = bench.git(&["merge-base", "--all", "HEAD^1", "HEAD^2"]);
        assert_eq!(printed.lines().count(), 2);
        bench.git(&["worktree", "add", "-q", "--detach", "../ours", "HEAD^1"]);
        let block = section();
        let block = block
            .split("```")
            .find(|block| block.contains("-C ../ours merge"));
        let wanted = "git -C ../ours merge --no-commit \"<merge>^2\"";
        let wanted = format!("\n{wanted}\npostretro map merge ../ours/{CRYPT}\n");
        assert_eq!(block, Some(&*wanted));
        // `HEAD` is another commit there.
        let theirs = bench.git(&["rev-parse", "HEAD^2"]);
        bench.run(&["-C", "../ours", "merge", "--no-commit", &theirs]);
        let merge = format!("merge ../ours/{CRYPT}");
        let refused = crypt.run(&merge);
        assert_eq!(refused.code, 1);
        assert!(refused.stderr.contains("sconce") || refused.stderr.contains("light@200"));
        crypt.map(&format!("{merge} --prefer ours"));

        let merged = format!("../ours/{CRYPT}");
        assert!(crypt.groups(&merged).is_empty(), "{late}");
        assert_eq!(crypt.lamp(&merged), "300");
        assert!(bench.read(&merged).contains("9 9 24"));
    }
}

#[test]
fn the_guides_mend_of_a_map_put_back_keeps_what_the_other_branch_did_since() {
    let crypt = Crypt::of(Bench::new());
    let bench = &crypt.bench;
    crypt.branch("wing", &tomb("300", None, None));
    bench.save(CRYPT, &tomb("250", None, None), "ours");
    bench.git(&["tag", "first"]);
    let merged = tomb("300", None, None);
    for (branch, other) in [("main", "wing"), ("wing", "first")] {
        bench.checkout(branch);
        bench.stops(&["merge", other]);
        bench.save(CRYPT, &merged, "merged");
    }
    bench.save(CRYPT, &tomb("300", None, Some("torch")), "since");
    bench.checkout("main");
    bench.save(CRYPT, &tomb("200", None, None), "put back");
    bench.git(&["tag", "back"]);
    bench.git(&["merge", "-q", "--no-edit", "wing"]);
    assert_eq!(crypt.lamp(CRYPT), "300", "git took the other map unasked");

    mend_by(&crypt, ["HEAD^1", "HEAD^2", "back^"]);

    assert_eq!(crypt.lamp(MERGED), "200");
    assert_eq!(crypt.groups(MERGED), ["torch"]);
}

#[test]
fn the_guide_names_every_key_of_a_merges_json() {
    let section = section();
    let (_, keys) = section.split_once("**Under `--json`**").expect("it");
    let keys = keys.lines().next().expect("a paragraph");
    let project = Project::new();
    let of = |versions: [&str; 3]| {
        for (file, text) in ["base", "ours", "theirs"].iter().zip(versions) {
            let path = project.mod_root().join(format!("maps/{file}.map"));
            std::fs::write(path, text).expect("a file writes");
        }
        let line = "merge maps/base.map maps/ours.map maps/theirs.map -o maps/out.map --json";
        let words = super::resolved(&words(line), &project, &project.mod_root());
        let output = run(&words);
        let report: serde_json::Value = serde_json::from_str(&output.stdout).expect("json");
        let named: Vec<String> = report.as_object().expect("keys").keys().cloned().collect();
        for key in &named {
            assert!(keys.contains(&format!("`{key}`")), "{key}: {keys}");
        }
        (output.code, named.len())
    };
    let texts = ["48", "64", "96"].map(|speed| crypt(speed, false));
    let [base, ours, theirs] = texts.each_ref().map(String::as_str);
    assert_eq!(of([base, ours, base]).0, 0);
    assert_eq!(of([base, ours, theirs]).0, 1);
    assert_eq!(of([base, ours, ""]), (2, 2));
}
