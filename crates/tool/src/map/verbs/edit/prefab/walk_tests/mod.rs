//! Every refusal and skip over a prefab or an instance, reached by a run, and
//! each way out its message names walked: the commands in order, as printed,
//! and then the run that refused, which has to do what was asked. Where no
//! command can, the message says that only the author does.
//!
//! See: context/lib/testing_guide.md

mod held;
mod inside;
mod links;
mod reasons;
mod severed;
mod unfit;

use super::place_tests::{MAP, lamp};
use super::update_tests::rows;
use super::values_tests::commands;
use crate::map::document::Document;
use crate::map::prefab::test_mod::Mod;
use crate::map::test_maps::{cuboid, map, worldspawn};
use crate::map::view::{Group, ObjectId, View};

/// A field no message holds, to find each message's own words by.
const FIELD: &str = "\u{1}";

const VERBS: [&str; 14] = [
    "check",
    "clone",
    "extract",
    "place",
    "protect",
    "put",
    "remove",
    "rename-texture",
    "set",
    "ungroup",
    "unlink",
    "unprotect",
    "unset",
    "update-prefabs",
];

/// The run that says what is walked.
#[derive(Clone)]
enum First {
    /// It refuses and writes nothing.
    Refuses(Vec<String>),
    /// `update-prefabs` with these words leaves a link as it is.
    Leaves(Vec<String>),
    /// `check` of the map finds an instance that is not current.
    Finds,
}

fn refuses(words: &[&str]) -> First {
    First::Refuses(owned(words))
}

fn leaves(words: &[&str]) -> First {
    First::Leaves(owned(words))
}

fn owned(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

struct Walk {
    name: String,
    hall: Box<dyn Fn() -> Mod>,
    first: First,
    /// What the message says of this cause.
    says: Vec<String>,
    ways: Vec<Way>,
}

/// One way out. Several of one message are each walked on a mod of its own.
struct Way {
    /// The verb of each command it runs, in the message's order; `verb…` for
    /// a step the message describes and does not print, which `described`
    /// runs.
    runs: Vec<&'static str>,
    /// What stands in the place of each `<…>`.
    gaps: Vec<(&'static str, String)>,
    described: Option<Described>,
    /// Words that name something no command of the tool does, done first.
    by_hand: Option<(&'static str, Hand)>,
    then: Then,
    asked: Asked,
}

/// Runs a described step: its verb, and the run of that verb with words.
type Described = Box<dyn Fn(&Mod, &str, &dyn Fn(&[&str]))>;
type Hand = Box<dyn Fn(&Mod)>;
type Asked = Box<dyn Fn(&Mod)>;

/// What comes after the commands of a way.
enum Then {
    /// The run that refused, which now writes.
    Again,
    /// The verb that refused, with other words, as the message says.
    Instead(Vec<String>),
    /// Nothing: the commands did what was asked.
    Done,
}

/// A way of the commands `runs`, after which the first run is run again.
fn way(runs: &[&'static str]) -> Way {
    Way {
        runs: runs.to_vec(),
        gaps: Vec::new(),
        described: None,
        by_hand: None,
        then: Then::Again,
        asked: Box::new(|_| {}),
    }
}

/// The way back to a prefab file that git has.
fn from_git(file: &'static str, text: String) -> Way {
    Way {
        by_hand: Some((
            "back from git",
            Box::new(move |hall| hall.write(file, &text)),
        )),
        ..way(&[])
    }
}

impl Way {
    fn gap(mut self, gap: &'static str, word: impl Into<String>) -> Self {
        self.gaps.push((gap, word.into()));
        self
    }

    fn described(self, how: impl Fn(&Mod, &str, &dyn Fn(&[&str])) + 'static) -> Self {
        Self {
            described: Some(Box::new(how)),
            ..self
        }
    }

    fn instead(self, words: &[&str]) -> Self {
        Self {
            then: Then::Instead(owned(words)),
            ..self
        }
    }

    fn done(self) -> Self {
        Self {
            then: Then::Done,
            ..self
        }
    }

    fn asked(self, asked: impl Fn(&Mod) + 'static) -> Self {
        Self {
            asked: Box::new(asked),
            ..self
        }
    }
}

fn walk(
    name: impl Into<String>,
    hall: impl Fn() -> Mod + 'static,
    first: First,
    ways: Vec<Way>,
) -> Walk {
    Walk {
        name: name.into(),
        hall: Box::new(hall),
        first,
        says: Vec::new(),
        ways,
    }
}

impl Walk {
    fn says(mut self, words: impl Into<String>) -> Self {
        self.says.push(words.into());
        self
    }

    /// Run the first run, which has to be stopped by what holds each of the
    /// words of `reason`, and walk each way its message names.
    fn take(&self, reason: &str) {
        println!("{}", self.name);
        let hall = (self.hall)();
        let told = self.told(&hall, reason);
        let named: Vec<Vec<String>> = commands(&told)
            .into_iter()
            .filter(|words| printed(words))
            .collect();
        if self.ways.is_empty() {
            assert!(told.contains("nly the author can"), "{told}");
            // One that only looks may stand beside that.
            let looks = named.iter().all(|words| words[0] == "check");
            assert!(looks, "{told}");
            named.iter().for_each(|words| run(&hall, words));
            return;
        }
        let mut walked = vec![false; named.len()];
        for way in &self.ways {
            let hall = (self.hall)();
            let told = self.told(&hall, reason);
            if let Some((says, hand)) = &way.by_hand {
                assert!(told.contains(says), "{told}");
                hand(&hall);
            }
            for (at, step) in way.steps(&told) {
                if let Some(at) = at {
                    walked[at] = true;
                    run(&hall, &step);
                    continue;
                }
                let described = way.described.as_ref().expect("a step in words");
                described(&hall, &step[0], &|words| {
                    let words = owned(words);
                    // An option the message gives the step is among them.
                    assert!(step[1..].iter().all(|word| words.contains(word)));
                    run(&hall, &[&step[..1], &words].concat());
                });
            }
            match &way.then {
                Then::Done => {}
                Then::Again => self.again(&hall),
                Then::Instead(words) => run(&hall, words),
            }
            (way.asked)(&hall);
        }
        assert!(!walked.contains(&false), "not walked: {named:?} {told}");
    }

    /// What the first run says, once it has written nothing.
    fn told(&self, hall: &Mod, reason: &str) -> String {
        let before = files(hall);
        let told = match &self.first {
            First::Refuses(words) => {
                let output = hall.run(&words[0], &words_of(&words[1..]));
                assert_eq!(output.code, 1, "{words:?}: {output:?}");
                output.stderr
            }
            First::Leaves(words) => left(hall, &words_of(words)).swap_remove(0),
            First::Finds => found(hall).swap_remove(0),
        };
        assert_eq!(files(hall), before, "{}: it wrote", self.name);
        let says = self.says.iter().map(String::as_str);
        for words in reason.split(FIELD).chain(says) {
            assert!(told.contains(words), "{}: {words:?}: {told}", self.name);
        }
        told
    }

    fn again(&self, hall: &Mod) {
        match &self.first {
            First::Refuses(words) => run(hall, words),
            First::Leaves(words) => {
                assert_eq!(left(hall, &words_of(words)), Vec::<String>::new());
                let states = hall.states(MAP);
                let current = |(own, _): &(String, String)| own == "current";
                assert!(states.iter().all(current), "{states:?}");
            }
            First::Finds => assert_eq!(found(hall), Vec::<String>::new()),
        }
    }
}

impl Way {
    /// The commands of the way in `told`, the gaps filled in, each with its
    /// place among those printed whole; `None` for one only described.
    fn steps(&self, told: &str) -> Vec<(Option<usize>, Vec<String>)> {
        let filled = self
            .gaps
            .iter()
            .fold(told.to_string(), |told, (gap, word)| {
                told.replace(gap, word)
            });
        let mut whole = 0;
        let mut named = commands(&filled).into_iter().filter_map(|words| {
            let at = printed(&words).then_some(whole);
            whole += usize::from(at.is_some());
            VERBS.contains(&words[0].as_str()).then_some((at, words))
        });
        let steps = self.runs.iter().map(|&run| {
            let verb = run.trim_end_matches('…');
            let step = named.find(|(at, words)| words[0] == verb && at.is_some() == (run == verb));
            let (at, words) = step.unwrap_or_else(|| panic!("no `{run}`: {told}"));
            assert!(!words.iter().any(|word| word.contains('<')), "{words:?}");
            (at, words)
        });
        steps.collect()
    }
}

/// Whether a message prints a command whole, to be run as it stands.
fn printed(words: &[String]) -> bool {
    let names = words.get(1).is_some_and(|word| !word.starts_with("--"));
    names && VERBS.contains(&words[0].as_str())
}

/// The command `words` of a message on another mod, on `hall`.
fn here(words: &[String]) -> Vec<String> {
    let of = |word: &String| {
        let parts: Vec<&str> = word.split(std::path::is_separator).collect();
        let folder = |part: &&str| ["maps", "prefabs"].contains(part);
        match parts.iter().position(folder) {
            Some(at) if at > 0 => parts[at..].join("/"),
            _ => word.clone(),
        }
    };
    words.iter().map(of).collect()
}

fn words_of(words: &[String]) -> Vec<&str> {
    words.iter().map(String::as_str).collect()
}

fn run(hall: &Mod, words: &[String]) {
    let output = hall.run(&words[0], &words_of(&words[1..]));
    if words[0] == "check" {
        // No compiler is there to ask, which `check` of a map says.
        assert!(!output.stdout.is_empty(), "{words:?}: {}", output.stderr);
        return;
    }
    assert_eq!(output.code, 0, "{words:?}: {}", output.stderr);
}

/// What `update-prefabs` with `words` says of each link it leaves.
fn left(hall: &Mod, words: &[&str]) -> Vec<String> {
    let ran = rows(hall, words);
    let left = ran.into_iter().filter(|(_, done, _)| done == "left");
    left.map(|(_, _, reasons)| reasons).collect()
}

/// What `check` says of the map's instances.
fn found(hall: &Mod) -> Vec<String> {
    let (_, report) = hall.json("check", &[MAP]);
    let findings = report["findings"].as_array().expect("findings").iter();
    let instances = findings.filter(|finding| finding["rule"] == "instance");
    let message = |finding: &serde_json::Value| finding["message"].as_str().map(str::to_string);
    instances
        .map(|finding| message(finding).expect("a message"))
        .collect()
}

/// Every map and prefab of the mod, with its text.
fn files(hall: &Mod) -> Vec<(String, String)> {
    let folders = ["maps", "prefabs"].into_iter();
    let mut files: Vec<_> = folders
        .flat_map(|folder| {
            let held = std::fs::read_dir(hall.path(folder)).expect("a folder");
            held.map(move |file| {
                let name = file.expect("a file").file_name();
                format!("{folder}/{}", name.to_string_lossy())
            })
        })
        .map(|file| (file.clone(), hall.read(&file)))
        .collect();
    files.sort_unstable();
    files
}

/// What the map holds, or what its first group named `group` does, each thing
/// by what is drawn and played of it: `from` is where its pivot stands.
fn holds(text: &str, group: Option<&str>, from: [f64; 3]) -> Vec<String> {
    let document = Document::parse(text.to_string()).expect("a map");
    let view = View::of(&document);
    let group = group.map(|name| {
        let named = |group: &Group| {
            group.name == name || group.name.starts_with(&format!("prefab:{name}@"))
        };
        view.groups.iter().position(named).expect("the group")
    });
    let from = glam::DVec3::from_array(from);
    let place = |at: glam::DVec3| ((at - from) * 64.0).round() / 64.0 + 0.0;
    let inside = |object| {
        let mut around = view.enclosing_groups(object);
        group.is_none_or(|group| around.any(|held| held == group))
    };
    let mut held = Vec::new();
    for (at, brush) in view.brushes.iter().enumerate() {
        if inside(ObjectId::Brush(at)) {
            let faces = &document.entities[brush.source.0].brushes[brush.source.1].faces;
            let mut textures: Vec<&str> = faces
                .iter()
                .map(|face| face.surface.texture.as_str())
                .collect();
            textures.sort_unstable();
            let bounds = brush.bounds;
            let (min, max) = (place(bounds.min), place(bounds.max));
            held.push(format!("brush {min} {max} {textures:?}"));
        }
    }
    for (at, entity) in view.entities.iter().enumerate() {
        if inside(ObjectId::Entity(at)) {
            let own = view.entity(at);
            let told = |(key, _): &&(String, String)| {
                key != "origin" && (key == "_tb_protected_properties" || !key.starts_with("_tb_"))
            };
            let mut keys: Vec<_> = own.properties.iter().filter(told).collect();
            keys.sort_unstable();
            let bounds = entity.bounds;
            held.push(format!(
                "{keys:?} {} {}",
                place(bounds.min),
                place(bounds.max)
            ));
        }
    }
    for (at, own) in view.groups.iter().enumerate() {
        if inside(ObjectId::Group(at)) {
            let name = own.name.split('@').next().unwrap_or_default();
            held.push(format!("group {name}"));
        }
    }
    held.sort_unstable();
    held
}

/// The lamp with a brush no quarter turn puts on itself.
fn lamp_on_a_post() -> String {
    let post = cuboid([0.0; 3], [8.0, 16.0, 96.0], ["grid64"; 6]);
    let text = lamp();
    let (_, bulb) = text.split_once("\n}\n").expect("the lamp's light");
    map(&[worldspawn(&[post]), bulb.to_string()])
}

/// The last group named `name` that stands in no other, as a term.
fn loose(hall: &Mod, name: &str) -> String {
    let document = Document::parse(hall.read(MAP)).expect("a map");
    let view = View::of(&document);
    let loose = |&at: &usize| {
        let named = view.groups[at].name.split('@').next() == Some(name);
        named && view.enclosing_groups(ObjectId::Group(at)).next().is_none()
    };
    let at = (0..view.groups.len()).rev().find(loose);
    let id = view.groups[at.unwrap_or_else(|| panic!("no loose {name}"))].id;
    format!("group#{id}")
}
