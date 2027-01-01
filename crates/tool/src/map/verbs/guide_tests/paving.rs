//! The guide's paving recipe and script, taken from its text: a layout that
//! is run again changes nothing, a resized one keeps its slabs, and the
//! script stops over an author's edit.
//!
//! See: context/lib/testing_guide.md

use std::path::PathBuf;
use std::process::Command;

use postretro_test_built_binary::built_binary;

use super::{Project, guide_commands, guide_path, resolved, run, words, write_png};

const MAP: &str = "maps/yard.map";
const LAST: &str = "maps/yard.paving.recipe";
const SCRIPT: &str = "scratch/pave.py";
/// The first slab the guide's recipe lays.
const SLAB: &str = "'brush[260,104,0..308,152,4]'";

/// The guide's yard, with its script beside the map.
struct Yard {
    project: Project,
    /// The guide's own resize of the region.
    widen: String,
    /// Records of the script's writes, apart from the user's.
    cache: tempfile::TempDir,
}

/// The one block of the guide that `fence` opens and that holds `text`.
fn block(fence: &str, text: &str) -> String {
    let guide = std::fs::read_to_string(guide_path()).expect("the guide");
    let opens = format!("```{fence}\n");
    let blocks = guide.split(&opens).skip(1);
    let blocks = blocks.map(|rest| rest.split_once("```").expect("a closed block").0);
    let held: Vec<&str> = blocks.filter(|block| block.contains(text)).collect();
    assert_eq!(held.len(), 1, "one {fence} block holds {text}");
    held[0].to_string()
}

/// A Python 3 that runs. A test that skipped without one would read as one
/// that passed.
fn python() -> &'static str {
    let runs = |name: &&str| {
        let asked = Command::new(name).arg("--version").output();
        asked.is_ok_and(|told| {
            told.status.success() && String::from_utf8_lossy(&told.stdout).starts_with("Python 3")
        })
    };
    ["python3", "python"].into_iter().find(runs).expect(
        "neither `python3` nor `python` runs Python 3, and this test runs the guide's script; \
         install it, for example with `uv python install --default`",
    )
}

impl Yard {
    /// The guide's commands up to its first run of the script, in a map of
    /// `format`.
    fn bare(format: &str) -> Self {
        let guide = std::fs::read_to_string(guide_path()).expect("the guide");
        let commands = guide_commands(&guide).into_iter();
        let mut of_yard = commands.filter(|(_, words, _)| words.iter().any(|word| word == MAP));
        let project = Project::new();
        let root = project.mod_root();
        // Wider than a step between slabs, so a texture that shifts shows.
        write_png(&root.join("textures/concrete/floor_01.png"), 128);
        std::fs::write(root.join(SCRIPT), block("python", SCRIPT)).expect("the script writes");
        let mut widen = None;
        for (line, mut words, status) in of_yard.by_ref() {
            if words[0] == "push" {
                widen = Some(line);
                break;
            }
            if words[0] == "new" {
                words.extend(["--format".to_string(), format.to_string()]);
            }
            let output = run(&resolved(&words, &project, project.root.path()));
            assert_eq!(output.code, status, "{line}: {output:?}");
        }
        let widen = widen.expect("the guide widens the yard");
        Self {
            project,
            widen: widen.replacen("postretro map ", "", 1),
            cache: tempfile::tempdir().expect("a temp dir"),
        }
    }

    fn paved(format: &str) -> Self {
        let yard = Self::bare(format);
        yard.paves();
        yard
    }

    fn path(&self, file: &str) -> PathBuf {
        self.project.mod_root().join(file)
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.path(file)).expect("reads")
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.path(file), text).expect("writes");
    }

    /// Run one `postretro map` command to exit 0.
    #[track_caller]
    fn done(&self, line: &str) -> String {
        let output = run(&resolved(&words(line), &self.project, self.cache.path()));
        assert_eq!(output.code, 0, "{line}: {output:?}");
        output.stdout
    }

    /// Run the script as the guide does, from the folder that holds `maps/`:
    /// whether it was done, and what it printed.
    fn script(&self) -> (bool, String) {
        let output = Command::new(python())
            .args([SCRIPT, MAP])
            .current_dir(self.project.mod_root())
            .env("POSTRETRO", built_binary("postretro"))
            .env("POSTRETRO_MAP_CACHE_DIR", self.cache.path())
            .output()
            .expect("python runs");
        let copy = self.path("maps/yard.paving-check.map");
        assert!(!copy.exists(), "the copy it checks on is gone");
        let told = [output.stdout, output.stderr].concat();
        let told = String::from_utf8_lossy(&told).into_owned();
        (output.status.success(), told)
    }

    #[track_caller]
    fn paves(&self) {
        let (done, told) = self.script();
        assert!(done, "{told}");
    }

    /// The script stops, says each of `says`, and writes nothing.
    #[track_caller]
    fn stops(&self, says: &[&str]) {
        let before = self.read(MAP);
        let last = std::fs::read(self.path(LAST)).ok();
        let (done, told) = self.script();
        assert!(!done, "{told}");
        assert!(!told.contains("Traceback"), "{told}");
        for says in says {
            assert!(told.contains(says), "{says}: {told}");
        }
        assert_eq!(self.read(MAP), before);
        assert_eq!(std::fs::read(self.path(LAST)).ok(), last);
    }

    /// The paving group: its own keys, then each of its brushes, from `{`.
    fn group(&self) -> (Vec<String>, Vec<String>) {
        let text = self.read(MAP);
        let mut entities = text.split("// entity ").skip(1);
        let group = entities
            .find(|entity| entity.contains("\"_tb_name\" \"paving\""))
            .expect("the group");
        let keys = group.lines().filter(|line| line.starts_with('"'));
        let brushes = group.split("// brush ").skip(1);
        let brushes = brushes.map(|brush| {
            let faces = brush.lines().filter(|line| line.starts_with('('));
            faces.collect::<Vec<_>>().join("\n")
        });
        (keys.map(str::to_string).collect(), brushes.collect())
    }
}

#[test]
fn the_paving_recipe_run_again_leaves_the_file_byte_for_byte() {
    let yard = Yard::paved("valve");
    // The recipe the guide prints is the one its script wrote.
    let recipe = block("text", "remove members:paving");
    let written = yard.read(LAST);
    assert!(written.lines().eq(recipe.lines()), "{written}");

    yard.done("brush box maps/yard.map 32,32,0..64,64,64 --texture concrete/wall_03");
    yard.done("group maps/yard.map 'brush[32,32,0..64,64,64]' --name crate");
    let before = yard.read(MAP);
    yard.write("scratch/paving.recipe", &recipe);
    for _ in 0..2 {
        yard.done("apply maps/yard.map scratch/paving.recipe");
        assert_eq!(yard.read(MAP), before);
    }
    yard.paves();
    assert_eq!(yard.read(MAP), before);
}

#[test]
fn a_resized_yard_keeps_its_group_and_its_old_slabs() {
    for format in ["valve", "standard"] {
        let yard = Yard::bare(format);
        yard.done("layer maps/yard.map --name ground");
        yard.done("put maps/yard.map group:paving --into layer:ground");
        yard.paves();
        let (keys, slabs) = yard.group();
        assert!(keys.iter().any(|key| key.starts_with("\"_tb_layer\"")));
        assert_eq!(slabs.len(), 12);
        yard.write("scratch/before.map", &yard.read(MAP));

        yard.done(&yard.widen);
        yard.paves();
        let (widened, slabs) = yard.group();
        assert_eq!(widened, keys, "{format}");
        assert_eq!(slabs.len(), 15, "{format}");
        // Each old slab, its textures with it, pairs with one just like it:
        // only the region's brush is gone.
        let listed = |kind: &str| {
            let told = yard.done("diff scratch/before.map maps/yard.map");
            let lines = told.lines().filter(|line| line.starts_with(kind));
            lines.map(str::to_string).collect::<Vec<_>>()
        };
        assert_eq!(listed("changed: ").len(), 1, "{format}");
        assert_eq!(listed("removed: ").len(), 1, "{format}");

        // The recipe's last line is what keeps them.
        let recipe = yard.read(LAST);
        let (without, line) = recipe.trim_end().rsplit_once('\n').expect("lines");
        assert!(line.starts_with("face set "), "{line}");
        yard.write("scratch/without.recipe", without);
        yard.done("apply maps/yard.map scratch/without.recipe");
        assert!(listed("changed: 'brush").len() > 1, "{format}");
    }
}

#[test]
fn the_script_stops_over_an_edit_inside_the_group() {
    let light = "add maps/yard.map light --origin 300,100,40 light=100 _falloff_range=128 \
                 --into group:paving";
    let edited = "stopped: group paving was edited";
    for (edit, says) in [
        (
            format!("retexture maps/yard.map {SLAB} trim/cap"),
            "faces_retextured",
        ),
        (format!("move maps/yard.map {SLAB} 0,0,1"), "moved"),
        (format!("remove maps/yard.map {SLAB}"), "removed: 'brush["),
        (light.to_string(), "added: light@300,100,40"),
    ] {
        let yard = Yard::paved("valve");
        yard.done(&edit);
        yard.stops(&[edited, says]);
        // A resize since does not hide it.
        yard.done(&yard.widen);
        yard.stops(&[edited, says]);
    }
}

#[test]
fn the_script_stops_where_its_recipe_or_its_group_is_missing() {
    let yard = Yard::paved("valve");
    std::fs::remove_file(yard.path(LAST)).expect("the recipe goes");
    yard.stops(&["stopped: group paving is not empty", "is missing"]);

    for edit in [
        "ungroup maps/yard.map group:paving",
        "remove maps/yard.map group:paving",
        "remove maps/yard.map members:paving --all",
    ] {
        let yard = Yard::paved("valve");
        yard.done(edit);
        yard.stops(&["group paving is gone or empty"]);
    }
    // TrenchBroom renames a group; no verb does.
    let yard = Yard::paved("valve");
    let renamed = yard.read(MAP).replace("\"paving\"", "\"path\"");
    yard.write(MAP, &renamed);
    yard.stops(&["group paving is gone or empty"]);
}

#[test]
fn the_script_runs_after_an_edit_elsewhere() {
    let yard = Yard::paved("valve");
    let slabs = yard.group().1;
    yard.done("brush box maps/yard.map 600,0,0..760,500,8 --texture concrete/floor_01");
    yard.done("face set maps/yard.map 'brush[600,0,0..760,500,8]' scale=0.25");
    yard.done("add maps/yard.map light --origin 400,300,128 light=300 _falloff_range=512");
    let before = yard.read(MAP);
    yard.paves();
    assert_eq!(yard.read(MAP), before);
    assert_eq!(yard.group().1, slabs);
}

#[test]
fn the_script_runs_on_a_map_saved_in_another_spelling() {
    let yard = Yard::paved("valve");
    let before = yard.read(MAP);
    // Other ids, numbers and line ends, and no comment but the header's.
    let lines = before.lines().enumerate().filter(|(number, line)| {
        *number < 2 || !(line.starts_with("// entity") || line.starts_with("// brush"))
    });
    let respelled: Vec<String> = lines
        .map(|(_, line)| line.replace(" 260 ", " 260.000 "))
        .map(|line| line.replace("\"_tb_id\" \"1\"", "\"_tb_id\" \"41\""))
        .collect();
    let respelled = respelled.join("\r\n") + "\r\n";
    assert!(respelled.contains("260.000") && respelled.contains("\"41\""));
    yard.write(MAP, &respelled);
    yard.paves();
    let found = yard.done("find maps/yard.map members:paving");
    assert_eq!(found.lines().count(), 12, "{found}");
}

#[test]
fn the_script_runs_after_a_run_that_apply_refused() {
    let yard = Yard::bare("valve");
    let script = yard.read(SCRIPT);
    let broken = script.replace("--texture {TEXTURE}", "--textur {TEXTURE}");
    assert_ne!(broken, script);
    // On the first run, and on one over a layout that stands.
    for slabs in [12, 15] {
        if slabs == 15 {
            yard.done(&yard.widen);
        }
        yard.write(SCRIPT, &broken);
        yard.stops(&["apply: "]);
        yard.write(SCRIPT, &script);
        yard.paves();
        assert_eq!(yard.group().1.len(), slabs);
    }
}
