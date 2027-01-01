//! Repositories for tests over real git: a project that committed the one
//! line `*.map -merge`, and each way git stops over a map. Names nothing of
//! the crate, so that a process test can include it as a file.
//!
//! See: context/lib/testing_guide.md

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A way git comes to stop over a map both sides changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    Merge,
    Squash,
    Rebase,
    CherryPick,
    Revert,
    StashPop,
    StashApply,
    /// `git rebase --autostash`, which stops over the stash it made.
    Autostash,
}

pub(crate) const WAYS: [Way; 8] = [
    Way::Merge,
    Way::Squash,
    Way::Rebase,
    Way::CherryPick,
    Way::Revert,
    Way::StashPop,
    Way::StashApply,
    Way::Autostash,
];

/// A repository in a temp folder whose name has a space, its git apart from
/// the machine's settings.
pub(crate) struct Bench {
    folder: tempfile::TempDir,
}

impl Bench {
    /// A repository on `main` with the line committed.
    pub(crate) fn new() -> Self {
        let bench = Self::without_line();
        bench.write(".gitattributes", "*.map -merge\n");
        bench.commit("merge maps by content");
        bench
    }

    /// A fresh clone of this repository, with nothing set up in it. Who
    /// commits there is said where a person's own settings stand.
    pub(crate) fn cloned(&self) -> Self {
        let bench = Self::empty(
            "[user]\nname = test\nemail = test@example.com\n[commit]\ngpgsign = false\n",
        );
        let source = self.root().display().to_string();
        bench.git(&["clone", "-q", &source, "."]);
        bench
    }

    /// A folder with no repository yet, and the settings of whoever works in
    /// it.
    fn empty(settings: &str) -> Self {
        let folder = tempfile::tempdir().expect("a temp dir");
        std::fs::write(folder.path().join("config"), settings).expect("a git config");
        let bench = Self { folder };
        std::fs::create_dir(bench.root()).expect("a folder");
        bench
    }

    /// A repository with no commit: git merges its maps as text.
    pub(crate) fn without_line() -> Self {
        let bench = Self::empty("");
        bench.git(&["init", "-q", "-b", "main"]);
        // In the repository, so that the tool's own git reads them too,
        // whatever the machine sets.
        for (key, value) in [
            ("user.name", "test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
            ("core.autocrlf", "false"),
            ("rerere.enabled", "false"),
        ] {
            bench.git(&["config", key, value]);
        }
        bench
    }

    /// The top of the work tree.
    pub(crate) fn root(&self) -> PathBuf {
        self.folder.path().join("game project")
    }

    /// A file by its path from the top, parted by `/`.
    pub(crate) fn path(&self, file: &str) -> PathBuf {
        file.split('/')
            .fold(self.root(), |path, part| path.join(part))
    }

    /// Keeps `command`'s git apart from the machine's settings, and from a
    /// repository that a hook around the test names.
    pub(crate) fn isolate<'c>(&self, command: &'c mut Command) -> &'c mut Command {
        command
            .env("GIT_CONFIG_GLOBAL", self.folder.path().join("config"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_EDITOR", "true")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
    }

    /// Run git at the top, whatever its exit status.
    pub(crate) fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new("git");
        command.arg("-C").arg(self.root()).args(args);
        self.isolate(&mut command)
            .output()
            .unwrap_or_else(|error| panic!("these tests need `git` on PATH: {error}"))
    }

    /// What git prints, trimmed. Panics where it fails.
    pub(crate) fn git(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// Run git where it must stop over a conflict.
    pub(crate) fn stops(&self, args: &[&str]) {
        self.run(args);
        let open = self.git(&["ls-files", "--unmerged"]);
        assert!(!open.is_empty(), "git {args:?} did not stop");
    }

    /// Write a file, its folders made, and give its path.
    pub(crate) fn write(&self, file: &str, text: &str) -> PathBuf {
        let path = self.path(file);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        std::fs::write(&path, text).expect("a file writes");
        path
    }

    pub(crate) fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.path(file)).expect("a file")
    }

    /// Commit the whole work tree, and give the commit's short hash.
    pub(crate) fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "--short", "HEAD"])
    }

    /// Write a file and commit it.
    pub(crate) fn save(&self, file: &str, text: &str, message: &str) -> String {
        self.write(file, text);
        self.commit(message)
    }

    /// Start a branch at `from` and check it out.
    pub(crate) fn branch(&self, name: &str, from: &str) {
        self.git(&["checkout", "-q", "-b", name, from]);
    }

    pub(crate) fn checkout(&self, branch: &str) {
        self.git(&["checkout", "-q", branch]);
    }

    /// Git's index and the branches, to tell that a run changed neither.
    pub(crate) fn state(&self) -> String {
        [
            self.git(&["ls-files", "--stage"]),
            self.git(&["ls-files", "--resolve-undo"]),
            self.git(&["for-each-ref"]),
            self.git(&["rev-parse", "HEAD"]),
        ]
        .join("\n")
    }

    /// Have git stop over `file` in one way, its index holding these three
    /// versions. The commits say "the base", "our change" and "their change",
    /// and stand on `main` and `wing` where the way takes two branches.
    pub(crate) fn stop(&self, way: Way, file: &str, [base, ours, theirs]: [&str; 3]) {
        if way == Way::Revert {
            self.save(file, theirs, "the version before");
            self.save(file, base, "their change");
            self.save(file, ours, "our change");
            return self.stops(&["revert", "--no-edit", "HEAD~1"]);
        }
        self.save(file, base, "the base");
        match way {
            Way::StashPop | Way::StashApply => {
                self.write(file, theirs);
                self.git(&["stash", "push", "-q", "-m", "their change"]);
                self.save(file, ours, "our change");
                let verb = if way == Way::StashPop { "pop" } else { "apply" };
                self.stops(&["stash", verb]);
            }
            Way::Autostash => {
                self.branch("wing", "main");
                self.save("other.txt", "other", "other work");
                self.checkout("main");
                self.save(file, ours, "our change");
                self.checkout("wing");
                self.write(file, theirs);
                self.stops(&["rebase", "--autostash", "main"]);
            }
            _ => {
                self.branch("wing", "main");
                self.save(file, theirs, "their change");
                self.checkout("main");
                self.save(file, ours, "our change");
                match way {
                    Way::Merge => self.stops(&["merge", "wing"]),
                    Way::Squash => self.stops(&["merge", "--squash", "wing"]),
                    Way::CherryPick => self.stops(&["cherry-pick", "wing"]),
                    _ => {
                        self.checkout("wing");
                        self.stops(&["rebase", "main"]);
                    }
                }
            }
        }
    }
}

/// A folder in no repository, for what a run does without one.
pub(crate) fn no_repository() -> tempfile::TempDir {
    tempfile::tempdir().expect("a temp dir")
}

/// Run a command as a message spelled it: one shell line, from `folder`.
#[cfg(unix)]
pub(crate) fn shell(bench: &Bench, folder: &Path, line: &str) -> String {
    let mut command = Command::new("sh");
    command.current_dir(folder).args(["-c", line]);
    let output = bench.isolate(&mut command).output().expect("a shell");
    assert!(output.status.success(), "{line}: {output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}
