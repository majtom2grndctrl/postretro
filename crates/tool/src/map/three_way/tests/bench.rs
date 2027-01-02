//! A base, two recipes, and the map their merge leaves.
//!
//! See: context/lib/testing_guide.md

use std::collections::BTreeMap;

use crate::map::document::{Document, Face, SurfaceField};
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::prefab::protected_keys;
use crate::map::prefab::test_mod::Mod;
use crate::map::query::diff::content;
use crate::map::query::diff::textures::{TextureSizes, textures_folder};
use crate::map::three_way::{Conflict, Maps, Merged, Outcome, Report, Warnings, Who, merge};
use crate::map::view::containers::{GROUP_KEY, ID_KEY, LAYER_KEY, parse_id};
use crate::map::view::{Container, Owner, View};

pub(super) struct Trio {
    pub(super) hall: Mod,
    pub(super) base: String,
    pub(super) ours: String,
    pub(super) theirs: String,
}

pub(super) fn words(lines: &[String]) -> Vec<&str> {
    lines.iter().map(String::as_str).collect()
}

/// What `recipe` makes of `text` in `hall`.
#[track_caller]
pub(crate) fn edited(hall: &Mod, text: &str, recipe: &[&str]) -> String {
    if recipe.is_empty() {
        return text.to_string();
    }
    hall.write("maps/edited.map", text);
    hall.write("maps/recipe.txt", &recipe.join("\n"));
    let recipe_path = hall.path("maps/recipe.txt");
    let output = hall.run(
        "apply",
        &["maps/edited.map", &recipe_path.display().to_string()],
    );
    assert_eq!(output.code, 0, "{recipe:?}: {}", output.stderr);
    hall.read("maps/edited.map")
}

/// `base`, and what each recipe makes of it.
#[track_caller]
pub(super) fn trio(base: &str, ours: &[&str], theirs: &[&str]) -> Trio {
    let hall = Mod::new();
    let [ours, theirs] = [ours, theirs].map(|recipe| edited(&hall, base, recipe));
    Trio {
        hall,
        base: base.to_string(),
        ours,
        theirs,
    }
}

impl Trio {
    pub(super) fn texts(hall: Mod, base: &str, ours: &str, theirs: &str) -> Self {
        let [base, ours, theirs] = [base, ours, theirs].map(str::to_string);
        Self {
            hall,
            base,
            ours,
            theirs,
        }
    }

    /// What the merge says beside writing.
    #[track_caller]
    pub(super) fn warned(&self) -> Warnings {
        self.written(None).warnings
    }

    /// The same as its reader sees it.
    #[track_caller]
    pub(super) fn told(&self) -> Vec<String> {
        self.written(None).report.warnings
    }

    /// The same with the sides in each other's place.
    pub(super) fn swapped(&self) -> Self {
        Self::texts(Mod::new(), &self.base, &self.theirs, &self.ours)
    }

    pub(super) fn outcome(&self, prefer: Option<Who>) -> Outcome {
        let [base, ours, theirs] = [&self.base, &self.ours, &self.theirs]
            .map(|text| Document::parse(text.clone()).expect("a map"));
        let map = self.hall.path("maps/base.map");
        let sizes = TextureSizes::for_map(&map);
        let maps = Maps {
            base: Some(&base),
            others: &[],
            ours: &ours,
            theirs: &theirs,
            definitions: &Definitions::of(None),
            sizes: &sizes,
            textures: &textures_folder(&map),
            prefab: &|name| {
                let file = self.hall.path(&format!("prefabs/{name}.prefab.map"));
                Document::parse(std::fs::read_to_string(file).ok()?).ok()
            },
        };
        // As the command does, so that both mint the same ids.
        let words = format!("merge {}", blake3::hash(self.theirs.as_bytes()));
        merge(&maps, prefer, &words).unwrap_or_else(|fault| panic!("{fault}"))
    }

    #[track_caller]
    fn written(&self, prefer: Option<Who>) -> Merged {
        match self.outcome(prefer) {
            Outcome::Merged(merged) => *merged,
            Outcome::Conflicts(conflicts, _) => panic!("{conflicts:#?}"),
        }
    }

    /// What the command leaves with `--prefer` and the flags beside it, or why
    /// it wrote nothing.
    pub(super) fn run(&self, who: Who, flags: &[&str]) -> Result<String, String> {
        let maps = [
            ("maps/base.map", &self.base),
            ("maps/ours.map", &self.ours),
            ("maps/theirs.map", &self.theirs),
        ];
        for (file, text) in maps {
            self.hall.write(file, text);
        }
        let args = [
            "maps/base.map",
            "maps/ours.map",
            "maps/theirs.map",
            "-o",
            "maps/out.map",
            "--prefer",
            who.word(),
        ];
        let output = self.hall.run("merge", &[&args[..], flags].concat());
        match output.code {
            0 => Ok(self.hall.read("maps/out.map")),
            code => Err(format!("exit {code}: {}{}", output.stdout, output.stderr)),
        }
    }

    /// The map the merge writes.
    #[track_caller]
    pub(super) fn merged(&self) -> String {
        self.written(None).text().to_string()
    }

    #[track_caller]
    pub(super) fn preferring(&self, who: Who) -> String {
        self.written(Some(who)).text().to_string()
    }

    #[track_caller]
    pub(super) fn refused(&self) -> Vec<Conflict> {
        self.refused_over(&[])
    }

    #[track_caller]
    pub(super) fn conflicts(&self) -> (Vec<Conflict>, Report) {
        match self.outcome(None) {
            Outcome::Merged(merged) => panic!("it merged:\n{}", held(merged.text()).join("\n")),
            Outcome::Conflicts(conflicts, report) => (conflicts, report),
        }
    }

    /// The conflicts, whose report says of each why, lists what either side
    /// did, and names all of `names`.
    #[track_caller]
    pub(super) fn refused_over(&self, names: &[&str]) -> Vec<Conflict> {
        let (conflicts, report) = self.conflicts();
        assert_eq!(report.conflicts.len(), conflicts.len());
        let mut told = String::new();
        for stuck in &report.conflicts {
            assert!(!stuck.why.is_empty(), "{conflicts:#?}");
            let [ours, theirs] = &stuck.did;
            let lists = !ours.is_empty && !theirs.is_empty;
            assert!(lists, "{:?}\n{}{}", stuck.why, ours.text, theirs.text);
            told += &format!("{}\n{}{}", stuck.why.join("\n"), ours.text, theirs.text);
        }
        for name in names {
            assert!(told.contains(name), "{name} is not in:\n{told}");
        }
        conflicts
    }

    /// Two sides that did nothing but what they clash over, which `names`
    /// name: refused, whichever is `ours`, and preferring one leaves what it
    /// held.
    #[track_caller]
    pub(super) fn parts_over(&self, names: &[&str]) {
        for trio in [self, &self.swapped()] {
            trio.refused_over(names);
            same(&trio.preferring(Who::Ours), &trio.ours);
            same(&trio.preferring(Who::Theirs), &trio.theirs);
        }
    }

    /// [`Trio::parts_over`], and each preference lists all that the other
    /// side did.
    #[track_caller]
    pub(super) fn clashes_over(&self, names: &[&str]) {
        self.parts_over(names);
        for (who, dropped) in [(Who::Ours, &self.theirs), (Who::Theirs, &self.ours)] {
            let listed = listed(&self.written(Some(who)).report, who.other());
            assert_eq!(listed, self.changes(dropped), "{who:?}");
        }
    }

    /// What `diff` lists from the base to `side`.
    fn changes(&self, side: &str) -> Vec<String> {
        self.hall.write("maps/was.map", &self.base);
        self.hall.write("maps/now.map", side);
        let found = self.hall.run("diff", &["maps/was.map", "maps/now.map"]);
        entries(&found.stdout)
    }

    /// The merge, and the merge with the sides swapped, hold what `text`
    /// does.
    #[track_caller]
    pub(super) fn holds(&self, text: &str) {
        same(&self.merged(), text);
        same(&self.swapped().merged(), text);
    }

    /// Whichever side is `ours`, the merge gives no id twice, and the groups
    /// and layers of `ours`, none of which moved, keep theirs.
    #[track_caller]
    pub(super) fn keeps_ids(&self) {
        for trio in [self, &self.swapped()] {
            let merged = trio.merged();
            apart(&merged, ID_KEY);
            let merged = numbers(&merged);
            for (id, held) in numbers(&trio.ours) {
                assert_eq!(merged.get(&id), Some(&held));
            }
        }
    }
}

/// No two entities of `text` state one value of `key`.
#[track_caller]
pub(super) fn apart(text: &str, key: &str) {
    let document = Document::parse(text.to_string()).expect("a map");
    let held = document.entities.iter();
    let mut held: Vec<&str> = held.filter_map(|entity| entity.property(key)).collect();
    held.sort_unstable();
    let twin = held.windows(2).find(|pair| pair[0] == pair[1]);
    assert_eq!(twin, None, "{key}");
}

/// What `who` did, by the conflicts of `report`.
fn listed(report: &Report, who: Who) -> Vec<String> {
    let did = report.conflicts.iter().map(|stuck| match who {
        Who::Ours => stuck.did[0].text.as_str(),
        Who::Theirs => stuck.did[1].text.as_str(),
    });
    entries(&did.collect::<String>())
}

/// The objects a list of changes names, sorted.
fn entries(text: &str) -> Vec<String> {
    let is_entry = |line: &&str| !line.starts_with(' ');
    let mut found: Vec<String> = text.lines().filter(is_entry).map(str::to_string).collect();
    found.sort();
    found
}

/// `text` with each `_tb_id` put through `to`, and all that name it.
pub(crate) fn renumbered(text: &str, to: impl Fn(u64) -> u64) -> String {
    let mut document = Document::parse(text.to_string()).expect("a map");
    for entity in &mut document.entities {
        for key in [ID_KEY, GROUP_KEY, LAYER_KEY] {
            let id = entity.property(key).and_then(parse_id);
            if let Some(id) = id {
                entity.edit().set_property(key, &to(id).to_string());
            }
        }
    }
    document.print()
}

/// The ids of the groups and layers of a map, by name.
pub(crate) fn ids(text: &str) -> Vec<(String, u64)> {
    let document = Document::parse(text.to_string()).expect("a map");
    let view = View::of(&document);
    let groups = view
        .groups
        .iter()
        .map(|group| (group.name.clone(), group.id));
    let layers = view.layers.iter();
    let layers = layers.filter_map(|layer| Some((layer.name.clone(), layer.id?)));
    groups.chain(layers).collect()
}

/// Each group and layer by its id: its name, and where a group stands.
pub(super) fn numbers(text: &str) -> BTreeMap<u64, String> {
    let document = Document::parse(text.to_string()).expect("a map");
    let view = View::of(&document);
    let groups = view.groups.iter().map(|group| {
        let bounds = group.bounds.map(|bounds| content::bounds_text(&bounds));
        let at = bounds.unwrap_or_default();
        (group.id, format!("{} {at}", group.name))
    });
    let layers = view.layers.iter();
    let layers = layers.filter_map(|layer| Some((layer.id?, layer.name.clone())));
    groups.chain(layers).collect()
}

/// The id of the first group or layer called `name`.
pub(super) fn id_of(text: &str, name: &str) -> u64 {
    let mut ids = ids(text).into_iter();
    let found = ids.find(|(held, _)| held == name);
    found.expect("a group of that name").1
}

/// `recipe` after `first`, each on the map the one before left.
#[track_caller]
pub(super) fn one_after_the_other(base: &str, first: &[&str], recipe: &[&str]) -> String {
    let hall = Mod::new();
    let text = edited(&hall, base, first);
    edited(&hall, &text, recipe)
}

#[track_caller]
pub(super) fn same(found: &str, wanted: &str) {
    let (found, wanted) = (held(found), held(wanted));
    if found != wanted {
        let missing: Vec<&String> = wanted.iter().filter(|line| !found.contains(line)).collect();
        let more: Vec<&String> = found.iter().filter(|line| !wanted.contains(line)).collect();
        panic!("missing: {missing:#?}\nmore: {more:#?}\nof {found:#?}");
    }
}

/// Every object of a map by what it holds and the names of what holds it,
/// sorted: ids, and where things stand in the file, left out, and the
/// rotation that a Valve face states beside its axes, which draws nothing and
/// hangs on how many moves led to them, as does the turn of its texture that
/// an offset counts from.
pub(crate) fn held(text: &str) -> Vec<String> {
    let mut document = Document::parse(text.to_string()).expect("a map");
    for entity in &mut document.entities {
        for brush in &mut entity.edit().brushes {
            for face in &mut brush.edit().faces {
                // After two axes in brackets.
                if face.surface.states_axes() {
                    face.surface.fields[12] = SurfaceField::Number(0.0);
                    wrap_offsets(face);
                }
            }
        }
    }
    let index = Index::build(&document);
    let view = &index.view;
    let mut links: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut lines = Vec::new();
    for group in &view.groups {
        let placed = view.document.entities[group.source].property(TRANSFORMATION_KEY);
        let at = path(view, group.parent);
        if let Some(link) = group.link_id.as_deref() {
            let bounds = group.bounds.map(|bounds| content::bounds_text(&bounds));
            let copy = format!("{at}/{} {}", group.name, bounds.unwrap_or_default());
            links.entry(link).or_default().push(copy);
        }
        lines.push(format!("group {at}/{} {placed:?}", group.name));
    }
    for (_, mut copies) in links {
        copies.sort();
        lines.push(format!("linked: {}", copies.join(" | ")));
    }
    for layer in &view.layers {
        lines.push(format!("layer {}", layer.name));
    }
    lines.extend((0..view.entities.len()).map(|entity| entity_line(&index, entity)));
    lines.extend((0..view.brushes.len()).map(|brush| brush_line(&index, brush)));
    lines.sort();
    lines
}

/// The offsets of a face of a test texture, each in the texture's first turn.
fn wrap_offsets(face: &mut Face) {
    let size = match face.surface.texture.as_str() {
        "test/grid64" => [64.0, 64.0],
        "test/wide128x32" => [128.0, 32.0],
        _ => return,
    };
    for (field, size) in [4, 10].into_iter().zip(size) {
        if let SurfaceField::Number(offset) = &mut face.surface.fields[field] {
            let wrapped = offset.rem_euclid(size);
            // What rounding leaves just under a whole turn.
            *offset = if size - wrapped < 1e-6 { 0.0 } else { wrapped };
        }
    }
}

pub(super) fn entity_line(index: &Index<'_>, entity: usize) -> String {
    let view = &index.view;
    format!(
        "{} in {} {:?}",
        content::keys_text(index, entity, &[]),
        path(view, view.entities[entity].container),
        protected_keys(view.entity(entity)),
    )
}

pub(super) fn brush_line(index: &Index<'_>, brush: usize) -> String {
    let view = &index.view;
    let held = &view.brushes[brush];
    let owner = match held.owner {
        Owner::World => path(view, held.container),
        Owner::Entity(entity) => format!(
            "{} in {}",
            content::keys_text(index, entity, &[]),
            path(view, view.entities[entity].container),
        ),
    };
    format!(
        "brush {} {:?} in {owner}",
        content::bounds_text(&held.bounds),
        content::brush_content(index, brush),
    )
}

fn path(view: &View<'_>, container: Container) -> String {
    match container {
        Container::Layer(layer) => view.layers[layer].name.clone(),
        Container::Group(group) => {
            let group = &view.groups[group];
            format!("{}/{}", path(view, group.parent), group.name)
        }
    }
}
