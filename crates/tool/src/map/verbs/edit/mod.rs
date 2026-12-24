//! The edit verbs: `set`, `unset`, `add`, `remove`, the rigid verbs `move`,
//! `rotate`, `mirror` and `clone`, the container verbs `group`, `layer`,
//! `put`, `ungroup` and `unlink`, the face verbs `retexture`,
//! `rename-texture`, `face set`, `face align` and `face copy`, and the
//! geometry verbs `brush`,
//! `push`, `clip`, `carve`, `intersect`, which make brushes and reshape them.
//! Each opens one map and reads the project manifest above it, resolves its
//! selection once against the file as read, runs its operations as one
//! transaction, reports every object it changed, and writes atomically unless
//! `--dry-run`. `rename-texture` alone runs over many maps, each its own
//! transaction, saved as one batch.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod add;
#[cfg(test)]
mod blocked_tests;
mod brush;
mod clone;
#[cfg(test)]
mod clone_linked_tests;
#[cfg(test)]
mod clone_resolve_tests;
#[cfg(test)]
mod clone_tests;
mod containers;
mod copies;
mod ending;
mod exact_args;
mod face;
mod face_carry;
#[cfg(test)]
mod face_carry_tests;
mod faces;
mod grid_test;
mod group_ids;
mod light;
#[cfg(test)]
mod light_tests;
#[cfg(test)]
mod link_fixture;
mod linked;
mod linked_exact;
mod linked_facing;
#[cfg(test)]
mod linked_facing_tests;
#[cfg(test)]
mod linked_inner_tests;
mod linked_keys;
mod linked_proof;
mod linked_sync;
#[cfg(test)]
mod linked_tests;
#[cfg(test)]
mod lock_tests;
mod moves;
#[cfg(test)]
mod moves_tests;
mod new_face_report;
#[cfg(test)]
mod new_face_tests;
mod pivot;
#[cfg(test)]
mod pivot_tests;
mod reach;
#[cfg(test)]
mod reach_tests;
mod refs;
#[cfg(test)]
mod refs_tests;
mod remove;
#[cfg(test)]
mod remove_tests;
mod rename_texture;
#[cfg(test)]
mod rename_texture_tests;
mod reshape;
mod retexture;
#[cfg(test)]
mod retexture_tests;
mod rides;
#[cfg(test)]
mod rides_tests;
mod rigid;
#[cfg(test)]
mod selection_tests;
mod session;
mod set;
mod stacked;
#[cfg(test)]
mod style_tests;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod trenchbroom_tests;
mod turn;
#[cfg(test)]
mod turn_linked_tests;
#[cfg(test)]
mod turn_tests;
mod written;

use std::cell::OnceCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::args::Args;
use super::found::{exactly_one, find_all, read_words};
use super::input::{Input, Loaded};
use super::refusal::{Refusal, usage};
use crate::map::document::{Document, NodeId};
use crate::map::edit::new_face::{NewFaces, ProjectDefaults, Resolved};
use crate::map::editor::{self, Detector};
use crate::map::index::Index;
use crate::map::lost_write;
use crate::map::output::{Failure, Output};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::save::{self, Opened};
use crate::map::view::ObjectId;

pub(in crate::map::verbs) use face::COMMANDS as FACE_COMMANDS;
use session::check_lock;
pub(super) use session::{Common, Notes, Session};
pub(crate) use written::record_write;

/// Every verb that writes a map but `merge-brushes`, for dispatch and help.
/// `new` lives beside this module: it opens no map and edits none.
pub(crate) const EDIT_VERBS: &[&str] = &[
    "new",
    "set",
    "unset",
    "add",
    "remove",
    "move",
    "rotate",
    "mirror",
    "clone",
    "group",
    "layer",
    "put",
    "ungroup",
    "unlink",
    "retexture",
    "rename-texture",
    "face",
    "brush",
    "push",
    "clip",
    "carve",
    "intersect",
];

/// What a run reaches outside the map: where lost-write records live, how
/// it asks whether TrenchBroom runs, and the `prl-build` `leaks` runs when
/// no `--prl-build` names one. Tests pass their own.
pub(crate) struct Seams<'a> {
    pub(crate) cache: Option<PathBuf>,
    pub(crate) detector: &'a dyn Detector,
    /// `None` finds it beside this tool.
    pub(crate) prl_build: Option<PathBuf>,
}

impl Seams<'static> {
    /// The user's cache, the host's process list and the tool's own
    /// `prl-build`.
    pub(crate) fn system() -> Self {
        Self {
            cache: lost_write::cache_root(),
            detector: &editor::System,
            prl_build: None,
        }
    }
}

/// The options each edit verb takes besides `--json`, `--help` and `--all`.
pub(in crate::map::verbs) fn switches(verb: &str) -> &'static [&'static str] {
    match verb {
        "set" | "add" => &["--dry-run", "--undeclared", "--force-lock", "--with-refs"],
        "clone" => &["--dry-run", "--force-lock", "--linked"],
        "rotate" | "mirror" | "retexture" | "rename-texture" | "face" | "brush" | "push"
        | "clip" | "carve" | "intersect" | "group" | "layer" | "put" | "ungroup" | "unlink" => {
            &["--dry-run", "--force-lock"]
        }
        _ => &["--dry-run", "--force-lock", "--with-refs"],
    }
}

/// The options each edit verb takes with a value.
pub(in crate::map::verbs) fn valued(verb: &str) -> &'static [&'static str] {
    match verb {
        "add" => &["--resolve", "--origin", "--into"],
        "brush" => &[
            "--resolve",
            "--texture",
            "--grid",
            "--into",
            "--rise",
            "--steps",
            "--axis",
            "--sides",
            "--wall",
        ],
        "rotate" | "mirror" => &["--resolve", "--about", "--grid"],
        "clone" => &["--resolve", "--by", "--count", "--grid"],
        "group" => &["--resolve", "--name", "--into"],
        "layer" => &["--resolve", "--name"],
        "put" => &["--resolve", "--into"],
        "face" => &["--resolve", "--wrap"],
        "push" => &["--resolve", "--by", "--grid"],
        "clip" => &["--resolve", "--keep", "--grid", "--texture"],
        "carve" | "intersect" => &["--resolve", "--cutter", "--grid", "--texture"],
        _ => &["--resolve"],
    }
}

/// Run one edit verb.
pub(in crate::map::verbs) fn execute(
    verb: &str,
    mut args: Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    if verb == "rename-texture" {
        return rename_texture::rename_texture(&args, seams);
    }
    let map = Map::named(args.take_map(verb));
    let session = run(verb, &args, &map)?;
    let opened = map.opened().expect("the verb read the map");
    session.finish(opened, seams)
}

/// Plan one edit verb's run on `map`. `args` holds the words without the map.
fn run<'a>(verb: &str, args: &Args, map: &'a Map) -> Result<Session<'a>, Refusal> {
    // `brush` and `face` refuse a wrong shape or command first.
    if !matches!(verb, "brush" | "face") {
        map.needed_by(verb)?;
    }
    match verb {
        "set" => set::set(args, map),
        "unset" => set::unset(args, map),
        "add" => add::add(args, map),
        "remove" => remove::remove(args, map),
        "move" => moves::move_(args, map),
        "rotate" => turn::rotate(args, map),
        "mirror" => turn::mirror(args, map),
        "clone" => clone::clone(args, map),
        "group" => containers::group::group(args, map),
        "layer" => containers::layer::layer(args, map),
        "put" => containers::put::put(args, map),
        "ungroup" => containers::ungroup::ungroup(args, map),
        "unlink" => containers::unlink::unlink(args, map),
        "retexture" => retexture::retexture(args, map),
        "face" => face::face(args, map),
        "brush" => brush::brush(args, map),
        "push" => reshape::push::push(args, map),
        "clip" => reshape::cut::clip(args, map),
        "carve" => reshape::cut::carve(args, map),
        "intersect" => reshape::cut::intersect(args, map),
        _ => Err(usage(format!("unknown map command `{verb}`"))),
    }
}

/// The one map a verb edits: named, then read when the verb asks, so a bad
/// argument answers before a file that does not read.
struct Map {
    path: Option<String>,
    read: OnceCell<(Opened, Opening)>,
}

impl Map {
    fn named(path: Option<String>) -> Self {
        Self {
            path,
            read: OnceCell::new(),
        }
    }

    /// Refuse a run of `verb` that names no map.
    fn needed_by(&self, verb: &str) -> Result<(), Refusal> {
        match self.path {
            Some(_) => Ok(()),
            None => Err(usage(format!("{verb} needs a map"))),
        }
    }

    fn open(&self) -> Result<&Opening, Refusal> {
        if self.read.get().is_none() {
            let path = self.path.as_deref().expect("a verb names its map first");
            let _ = self.read.set(open(path)?);
        }
        let (_, opening) = self.read.get().expect("just read");
        Ok(opening)
    }

    /// The file behind the map, once a verb read it.
    fn opened(&self) -> Option<&Opened> {
        self.read.get().map(|(opened, _)| opened)
    }
}

/// One map as an edit reads it: an [`Input`], so the read surface's
/// selection runs on it unchanged, with the new-face rule of the project
/// above it.
pub(super) struct Opening {
    pub(super) input: Input,
    pub(super) new_faces: NewFaces,
    sizes: OnceCell<TextureSizes>,
}

impl Opening {
    /// The alignment a new face of `texture` takes in this map as read.
    pub(super) fn new_face(&self, texture: &str) -> Resolved {
        self.new_faces.resolve(self.document(), texture)
    }

    fn document(&self) -> &Document {
        &self.input.maps[0].document
    }

    /// The textures the map's faces name, listed on first use.
    pub(super) fn sizes(&self) -> &TextureSizes {
        self.sizes
            .get_or_init(|| TextureSizes::for_map(Path::new(&self.input.typed)))
    }
}

/// Open `path` for an edit: read and parse the map, then read the
/// `postretro.toml` above it, every edit verb's one manifest read, before
/// any planning. No manifest found means TrenchBroom's built-in face
/// defaults; one the shared reader refuses stops the edit, exit status 1.
pub(super) fn open(path: &str) -> Result<(Opened, Opening), Refusal> {
    let typed = path.to_string();
    let fail = |failure| Refusal::failure(Some(typed.clone()), failure);
    if Path::new(path).is_dir() {
        return Err(fail(Failure::Input(
            "an edit takes one map, not a directory".to_string(),
        )));
    }
    let opened = save::open(Path::new(path)).map_err(|message| fail(Failure::Input(message)))?;
    let document = Document::parse(opened.text.clone())
        .map_err(|error| fail(Failure::Input(error.to_string())))?;
    let project = ProjectDefaults::above(Path::new(path))
        .map_err(|message| fail(Failure::Refused(message)))?;
    let opening = Opening {
        input: Input {
            typed: typed.clone(),
            is_directory: false,
            maps: vec![Loaded {
                file: typed,
                document,
            }],
        },
        new_faces: NewFaces::new(project),
        sizes: OnceCell::new(),
    };
    Ok((opened, opening))
}

/// The objects `terms` select: one, or any number with `--all` or by
/// descriptors that each name one. `all` is `None` for an option's value,
/// which takes one object.
pub(super) fn select(
    input: &Input,
    index: &Index<'_>,
    terms: &[String],
    all: Option<bool>,
) -> Result<Vec<ObjectId>, Refusal> {
    let indices = std::slice::from_ref(index);
    let words = read_words(input, indices, terms)?;
    let found = find_all(input, indices, &words)?;
    exactly_one(input, indices, &found, terms, all)?;
    Ok(found
        .objects
        .into_iter()
        .map(|(_, object)| object)
        .collect())
}

/// The entity node an object stands for, if it is one entity.
pub(super) fn entity_node(index: &Index<'_>, object: ObjectId) -> Option<NodeId> {
    let view = &index.view;
    let position = match object {
        ObjectId::Worldspawn => view.worldspawn?,
        ObjectId::Entity(entity) => view.entities[entity].source,
        _ => return None,
    };
    Some(view.document.entities[position].id)
}

/// A refusal naming each object's problem, one per line.
pub(super) fn refused(input: &Input, problems: &[String]) -> Refusal {
    let mut message = String::from("refused; nothing written");
    for problem in problems {
        let _ = write!(message, "\n  {problem}");
    }
    Refusal::failure(Some(input.typed.clone()), Failure::Refused(message))
}
