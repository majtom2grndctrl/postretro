//! Every recipe of `docs/items-and-shops.md`, copied off the page as a modder
//! would and loaded in TypeScript and in Luau: the mod, then the level script in
//! a room that holds what the recipes look for.
//!
//! A block is a file where its first line is a comment that names one, and the
//! level script where that comment begins "The level's script". Any other block
//! is keys for `defineMod`, or the player's `health`, which the page prints in
//! TypeScript alone. What the page says to list "In `defineMod`" is listed.
//!
//! To add a recipe, add a row to [`RECIPES`] where it stands on the page. Name its
//! blocks, and write in `also` whatever the reader has to add that the page only
//! describes. Put a tag its level script looks for in [`room`].
//! See: context/lib/testing_guide.md · context/lib/items.md

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use postretro_level_format::data_script::DataScriptSection;
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::runtime::ModManifestResult;
use postretro_test_log_capture::LogCapture;
use serde_json::Value;

use super::item_level_fixture_tests::place;
use super::level_host::Level;
use super::map_groups_test_map::{RoomMap, box_brush, load};

struct Recipe {
    heading: &'static str,
    /// Its TypeScript blocks in page order: a file by its name, the level script
    /// as `level`, and keys by the first of them and its colon. Of several blocks
    /// of keys a reader picks one.
    blocks: &'static [&'static str],
    /// The heading in the scripting reference it takes one more file from, and
    /// that file's name.
    borrows: Option<(&'static str, &'static str)>,
    /// Entries for `defineMod` that the page leaves to its reader, in TypeScript.
    also: &'static [&'static str],
}

const fn recipe(heading: &'static str, blocks: &'static [&'static str]) -> Recipe {
    Recipe {
        heading,
        blocks,
        borrows: None,
        also: &[],
    }
}

/// The files every recipe imports from.
const SHARED: &str = "How the recipes fit together";

const RECIPES: &[Recipe] = &[
    recipe(SHARED, &["resources", "skills", "items"]),
    Recipe {
        borrows: Some(("Hold to trade", "trade")),
        also: &["input: { commands: [trade] }"],
        ..recipe("Hold to trade", &["trade-prompt"])
    },
    recipe("After a while", &["itemSpawns:"]),
    Recipe {
        also: &["defaultNpcLifeStates: defaultNpcLifeStates"],
        ..recipe("After so many kills or shots", &["hunt", "level"])
    },
    recipe(
        "When a door opens, a wave starts or a switch is pressed",
        &["level"],
    ),
    recipe("When a player runs out", &["level"]),
    recipe("A crate that never runs out", &["level"]),
    recipe("Never again in this run", &["itemSpawns:"]),
    recipe("Weapons on the floor", &["itemSpawns:", "itemSpawns:"]),
    recipe("A weapon with a battery of its own", &["arc-gun"]),
    recipe("A shop shelf", &["item-prompt"]),
    recipe("A vending machine", &["vending", "level"]),
    recipe("One that stays open for the run", &["vault", "level"]),
    recipe(
        "One that sells again each time the level loads",
        &["toll", "level"],
    ),
    recipe("A shop menu", &["shop", "level"]),
    Recipe {
        // A menu to put its row in.
        also: &[
            r#"uiTrees: [defineUiTree({ name: "skills", tree: Tree({ anchor: "center", offset: [0, 0], captureMode: "capture", initialFocus: "raiseVigor" }, raiseVigorRow) })]"#,
        ],
        ..recipe("An upgrade whose price rises", &["vigor", "health:"])
    },
    recipe("Two ways to save", &["saves:", "saves:", "level"]),
];

/// The player the page calls the reader's own, in TypeScript, where `HEALTH`
/// stands for the block a recipe may have for it.
const PLAYER: &str = r#"defineEntity({
  canonicalName: "player",
  components: {
    HEALTH
    inventory: { loadout: [] },
    movement: {
      capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 },
      ground: { speed: { walk: 7, run: 11, crouch: 3 }, accel: 10, stepHeight: 0.3 },
      air: {
        forwardSteer: 0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false,
        jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0,
      },
      fall: { terminalVelocity: 40 },
    },
  },
})"#;

/// `text` of the frame or of a block of keys as its Luau reader writes it. It
/// holds literals, names and method calls on a call's result, and no more.
fn in_luau(text: &str) -> String {
    [(": ", " = "), ("[", "{"), ("]", "}"), (").", "):")]
        .iter()
        .fold(text.to_owned(), |text, (ts, luau)| text.replace(ts, luau))
}

/// A room with one of each thing a level script of the page looks for.
fn room() -> LevelWorld {
    static COMPILED: OnceLock<Vec<u8>> = OnceLock::new();
    load(COMPILED.get_or_init(|| {
        let mut map = RoomMap::for_copies(2);
        let tags = ("_tags", "arena_health arena_shells");
        place(
            &mut map,
            "item_spawn",
            [32, 96],
            &[("item", "medkit"), tags],
        );
        map.door(1, "", "vault_door toll_gate", false, 64);
        map.entity(
            &[
                ("classname", "trigger_volume"),
                ("activation", "touch"),
                ("fire_mode", "multiple"),
                ("_tags", "vending vault_plate toll_plate shop save_station"),
            ],
            &box_brush([176, 80, 0], [208, 112, 48]),
        );
        map.compile_bytes()
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    TypeScript,
    Luau,
}

const BOTH: [Language; 2] = [Language::TypeScript, Language::Luau];

/// What stands under one heading of a page, up to the next.
#[derive(Default)]
struct Section {
    heading: String,
    prose: Vec<String>,
    typescript: Vec<String>,
    luau: Vec<String>,
    /// The languages of its other blocks.
    others: Vec<String>,
}

impl Section {
    fn blocks(&self, language: Language) -> &[String] {
        match language {
            Language::TypeScript => &self.typescript,
            Language::Luau => &self.luau,
        }
    }

    /// Its blocks that are files of their own, by name.
    fn files(&self, language: Language) -> impl Iterator<Item = (&str, &str)> {
        let named = self.blocks(language).iter();
        named
            .map(|block| (name(block), block.as_str()))
            .filter(|(name, _)| !name.ends_with(':'))
    }

    /// The `defineMod` entries its text lists.
    fn listed(&self) -> impl Iterator<Item = &str> {
        let lines = self.prose.iter();
        lines
            .filter(|line| line.starts_with("In `defineMod`: "))
            .flat_map(|line| line.split('`').skip(1).step_by(2))
            .filter(|code| code.contains(": "))
    }
}

fn page(file: &str) -> Vec<Section> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../docs")
        .join(file);
    let text = std::fs::read_to_string(path).expect("the page reads");
    let mut sections = vec![Section::default()];
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let section = sections.last_mut().unwrap();
        if let Some(language) = line.trim_start().strip_prefix("```") {
            let block = lines.by_ref().take_while(|line| line.trim() != "```");
            let block = block.collect::<Vec<_>>().join("\n");
            match language {
                "typescript" => section.typescript.push(block),
                "lua" => section.luau.push(block),
                other => section.others.push(other.to_owned()),
            }
        } else if line.starts_with('#') {
            sections.push(Section {
                heading: line.trim_start_matches('#').trim().to_owned(),
                ..Section::default()
            });
        } else {
            section.prose.push(line.to_owned());
        }
    }
    sections
}

/// What [`Recipe::blocks`] calls `block`.
fn name(block: &str) -> &str {
    let first = block.lines().next().unwrap_or_default();
    let comment = first.strip_prefix("// ").or(first.strip_prefix("-- "));
    match comment {
        Some(comment) if comment.starts_with("The level's script") => "level",
        Some(comment) => {
            let file = comment.split(' ').next().unwrap();
            file.strip_suffix(".ts")
                .or(file.strip_suffix(".luau"))
                .unwrap_or_else(|| panic!("`{first}` names a script"))
        }
        None => {
            let end = first.find(':').map_or(first.len(), |colon| colon + 1);
            &first[..end]
        }
    }
}

/// Add `line`, one `key: value` of a manifest, to `fields`. A second list of one
/// key joins the first.
fn add(fields: &mut BTreeMap<String, String>, line: &str) {
    let (key, value) = line
        .trim_end_matches(',')
        .split_once(": ")
        .unwrap_or_else(|| panic!("`{line}` is one key of `defineMod`"));
    if let Some(had) = fields.get_mut(key) {
        let more = value.strip_prefix('[');
        had.truncate(had.len() - 1);
        *had += ", ";
        *had += more.unwrap_or_else(|| panic!("`{key}` is said twice and is no list"));
    } else {
        fields.insert(key.to_owned(), value.to_owned());
    }
}

/// A recipe as its reader has it, short of the language.
struct Copied<'a> {
    /// Each file's name, with its text in each of [`BOTH`].
    files: Vec<(&'a str, [String; 2])>,
    level: Option<[&'a str; 2]>,
    player: String,
    manifest: BTreeMap<String, String>,
}

impl<'a> Copied<'a> {
    /// `recipe` with `keys`, the block of them a reader picked.
    fn new(recipe: &'a Recipe, pages: &'a [Vec<Section>; 2], keys: Option<&str>) -> Self {
        let [recipes, reference] = pages;
        let under = |page: &'a [Section], heading: &str| {
            let section = page.iter().find(|section| section.heading == heading);
            section.unwrap_or_else(|| panic!("the page has `{heading}`"))
        };
        let (shared, own) = (under(recipes, SHARED), under(recipes, recipe.heading));
        let sections = match recipe.heading {
            SHARED => vec![shared],
            _ => vec![shared, own],
        };

        let in_both = |section: &'a Section, name: &str| {
            BOTH.map(|language| {
                let found = section.files(language).find(|(file, _)| *file == name);
                found
                    .unwrap_or_else(|| panic!("`{name}` in {language:?}"))
                    .1
            })
        };
        let mut files: Vec<(&str, [String; 2])> = Vec::new();
        for &section in &sections {
            for (name, _) in section.files(Language::TypeScript) {
                if name != "level" {
                    files.push((name, in_both(section, name).map(str::to_owned)));
                }
            }
        }
        if let Some((heading, name)) = recipe.borrows {
            let section = under(reference, heading);
            let [ts, luau] = BOTH.map(|language| &section.blocks(language)[0]);
            let luau = format!(
                "local Postretro = require(\"postretro\")\n{luau}\nreturn {{ {name} = {name} }}"
            );
            files.push((name, [ts.clone(), luau]));
        }

        let health = own.typescript.iter().find(|block| name(block) == "health:");
        let health = health.map_or("health: { max: 100 },", String::as_str);
        let mut manifest = BTreeMap::new();
        let listed = sections.iter().flat_map(|section| section.listed());
        let picked = keys.iter().flat_map(|keys| keys.lines());
        for line in listed.chain(picked).chain(recipe.also.iter().copied()) {
            add(&mut manifest, line);
        }
        Self {
            files,
            level: recipe
                .blocks
                .contains(&"level")
                .then(|| in_both(own, "level")),
            player: PLAYER.replace("HEALTH", health),
            manifest,
        }
    }

    fn start_script(&self, language: Language) -> String {
        let entries = self.manifest.iter();
        let entries: String = entries
            .map(|(key, value)| format!("  {key}: {value},\n"))
            .collect();
        let mut script = match language {
            Language::TypeScript => String::from(
                "import { defineEntity, defineMod, read } from \"postretro\";\n\
                 import { Tree, defineUiTree } from \"postretro/ui\";\n",
            ),
            Language::Luau => String::from(
                "local Postretro, UI = require(\"postretro\"), require(\"postretro/ui\")\n\
                 local defineEntity, defineMod, read = Postretro.defineEntity, Postretro.defineMod, Postretro.read\n\
                 local Tree, defineUiTree = UI.Tree, UI.defineUiTree\n",
            ),
        };
        for (file, [ts, luau]) in &self.files {
            let exports: Vec<&str> = ts
                .lines()
                .filter_map(|line| line.strip_prefix("export const "))
                .filter_map(|line| line.split([' ', ':']).next())
                .collect();
            // A Luau file returns its one thing itself, or a table of several.
            let alone = luau.lines().any(|line| {
                line.starts_with("return Postretro.") || line.starts_with("return UI.")
            });
            let names = exports.join(", ");
            script += &match language {
                Language::TypeScript => format!("import {{ {names} }} from \"./{file}\";\n"),
                Language::Luau if alone => format!("local {names} = require(\"./{file}\")\n"),
                Language::Luau => format!(
                    "local file = require(\"./{file}\")\nlocal {names} = file.{}\n",
                    exports.join(", file.")
                ),
            };
        }
        let named = "name: \"Doc recipe\", id: \"doc-recipe\", version: \"1.0.0\"";
        let manifest = format!("defineMod({{\n  {named},\n{entries}}})");
        script += &match language {
            Language::TypeScript => format!(
                "const player = {};\nexport default {manifest};\n",
                self.player
            ),
            Language::Luau => in_luau(&format!(
                "local player = {}\nreturn {manifest}\n",
                self.player
            )),
        };
        script
    }

    /// The mod, and the level it is played in.
    fn load(&self, language: Language) -> Level {
        let root = tempfile::tempdir().expect("a mod root");
        let write = |file: &str, text: &str| std::fs::write(root.path().join(file), text).unwrap();
        let (at, extension) = match language {
            Language::TypeScript => (0, "ts"),
            Language::Luau => (1, "luau"),
        };
        for (file, texts) in &self.files {
            write(&format!("{file}.{extension}"), &texts[at]);
        }
        let compiled = |file: &str, text: &str| match language {
            Language::TypeScript => {
                write(file, text);
                postretro_script_compiler::bundle_entry(&root.path().join(file))
                    .unwrap_or_else(|error| panic!("{file} bundles: {error:#}"))
            }
            Language::Luau => text.to_owned(),
        };
        let start = compiled("mod.ts", &self.start_script(language));
        let (start_script, level_script) = match language {
            Language::TypeScript => ("start-script.js", "level.js"),
            Language::Luau => ("start-script.luau", "level.luau"),
        };
        write(start_script, &start);
        let mut world = room();
        world.data_script = self.level.map(|texts| DataScriptSection {
            compiled_bytes: compiled("level.ts", texts[at]).into_bytes(),
            source_path: level_script.to_owned(),
        });
        let mut level = Level::install_whole_mod(root.path(), world);
        level.run(5);
        level
    }
}

fn manifest(level: &Level) -> ModManifestResult {
    let session = level.app.session.as_ref().unwrap();
    let runtime = &session.scripting.script_runtime;
    runtime.mod_manifest().expect("the mod loads").clone()
}

/// The lists `setupLevel` returned, each with its length.
fn lists(level: &Level) -> BTreeMap<String, usize> {
    let wire = level.wire.as_deref().expect("the level script runs");
    let Value::Object(returned) = serde_json::from_str(wire).unwrap() else {
        panic!("setupLevel returned {wire}");
    };
    returned
        .into_iter()
        .map(|(key, list)| (key, list.as_array().map_or(0, Vec::len)))
        .collect()
}

#[test]
fn every_recipe_of_the_page_is_listed_here() {
    let page = page("items-and-shops.md");
    let on_page: Vec<(&str, Vec<&str>)> = page
        .iter()
        .filter(|section| !(section.typescript.is_empty() && section.luau.is_empty()))
        .map(|section| {
            let blocks = section.typescript.iter().map(|block| name(block));
            (section.heading.as_str(), blocks.collect())
        })
        .collect();
    let listed: Vec<(&str, Vec<&str>)> = RECIPES
        .iter()
        .map(|recipe| (recipe.heading, recipe.blocks.to_vec()))
        .collect();
    assert_eq!(on_page, listed, "the head of this file says how to add one");

    for section in &page {
        let [ts, luau] = BOTH.map(|language| {
            let files = section.files(language).map(|(name, _)| name);
            files.collect::<Vec<_>>()
        });
        assert_eq!(ts, luau, "the files of `{}`", section.heading);
        assert_eq!(luau.len(), section.luau.len(), "`{}`", section.heading);
        // Map keys and a shell command, and no script under another name.
        let known = |other: &String| other.is_empty() || other == "bash";
        let heading = &section.heading;
        assert!(
            section.others.iter().all(known),
            "`{heading}`: {:?}",
            section.others
        );
    }
}

#[test]
fn every_recipe_of_the_page_loads_alike_in_both_languages_without_a_warning() {
    let pages = ["items-and-shops.md", "scripting-reference.md"].map(page);
    for recipe in RECIPES {
        let own = pages[0]
            .iter()
            .find(|section| section.heading == recipe.heading);
        let own = own.unwrap_or_else(|| panic!("the page has `{}`", recipe.heading));
        let keys = |block: &&String| name(block).ends_with(':') && name(block) != "health:";
        let mut choices: Vec<Option<&str>> = own
            .typescript
            .iter()
            .filter(keys)
            .map(|keys| Some(keys.as_str()))
            .collect();
        if choices.is_empty() {
            choices.push(None);
        }
        for keys in choices {
            let case = format!("{}: {}", recipe.heading, keys.unwrap_or_default());
            let copied = Copied::new(recipe, &pages, keys);
            let log = LogCapture::start();
            let [ts, luau] = BOTH.map(|language| {
                println!("{case} in {language:?}"); // says where a load failed
                copied.load(language)
            });

            if copied.level.is_some() {
                let returned = lists(&ts);
                assert_eq!(returned, lists(&luau), "{case}");
                let bare = returned.values().any(|&length| length == 0);
                assert!(
                    !bare,
                    "{case}: the room has what it looks for: {returned:?}"
                );
            }
            let [ts, luau] = [&ts, &luau].map(manifest);
            assert!(ts.entities == luau.entities, "{case}: entities differ");
            assert_eq!(ts.resources, luau.resources, "{case}");
            assert_eq!(ts.store_declarations, luau.store_declarations, "{case}");
            assert_eq!(ts.transactions, luau.transactions, "{case}");
            assert_eq!(ts.reactions, luau.reactions, "{case}");
            assert_eq!(ts.player_events, luau.player_events, "{case}");
            assert_eq!(ts.events, luau.events, "{case}");
            let states = [&ts, &luau].map(|mod_| &mod_.default_npc_life_states);
            assert_eq!(states[0], states[1], "{case}");
            assert_eq!(ts.item_spawns, luau.item_spawns, "{case}");
            assert_eq!(ts.dropped_wieldables, luau.dropped_wieldables, "{case}");
            assert_eq!(ts.saves, luau.saves, "{case}");
            assert_eq!(ts.input, luau.input, "{case}");
            assert_eq!(ts.ui_trees, luau.ui_trees, "{case}");

            let warnings: Vec<String> = log
                .records()
                .into_iter()
                // The level loader speaks of this test's own room, and the
                // page's models are the reader's to supply.
                .filter(|record| !record.target.starts_with("postretro_level_loader"))
                .filter(|record| record.level <= log::Level::Warn)
                .map(|record| record.message)
                .filter(|message| !message.contains(".gltf"))
                .collect();
            assert!(warnings.is_empty(), "{case}: {warnings:#?}");
        }
    }
}
