//! The edit verbs: `set`, `unset`, `add`, `remove`, the rigid verbs `move`,
//! `rotate`, `mirror` and `clone`, the container verbs `group`, `layer`,
//! `put`, `ungroup` and `unlink`, the prefab verbs `extract`, `place`,
//! `update-prefabs`, `protect` and `unprotect`, the face verbs `retexture`, `rename-texture`, `face set`, `face align` and `face copy`, and the
//! geometry verbs `brush`,
//! `push`, `clip`, `carve`, `intersect`, which make brushes and reshape them.
//! Each opens one map and reads the project manifest above it, resolves its
//! selection once against the file as read, runs its operations as one
//! transaction, reports every object it changed, and writes atomically unless
//! `--dry-run`. `rename-texture` and `update-prefabs` run over many maps, each
//! its own transaction, saved as one batch. `apply` runs a recipe of the others as
//! one edit: each line plans against the map the lines before it left.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod add;
mod apply;
mod beside;
#[cfg(test)]
mod blocked_tests;
mod brush;
mod chain;
mod clone;
#[cfg(test)]
mod clone_linked_tests;
#[cfg(test)]
mod clone_resolve_tests;
#[cfg(test)]
mod clone_tests;
mod containers;
mod copies;
#[cfg(test)]
mod definitions_tests;
mod ending;
mod exact_args;
mod face;
mod face_carry;
#[cfg(test)]
mod face_carry_tests;
mod faces;
#[cfg(test)]
mod fraction_tests;
mod grid_test;
mod group_ids;
mod light;
#[cfg(test)]
mod light_tests;
#[cfg(test)]
pub(in crate::map::verbs) mod link_fixture;
mod linked;
mod linked_exact;
mod linked_facing;
#[cfg(test)]
mod linked_facing_tests;
#[cfg(test)]
pub(in crate::map::verbs) mod linked_inner_tests;
mod linked_keys;
mod linked_proof;
mod linked_sync;
#[cfg(test)]
mod linked_tests;
#[cfg(test)]
mod lock_tests;
mod many;
mod moves;
#[cfg(test)]
pub(crate) mod moves_tests;
mod names;
mod new_face_report;
#[cfg(test)]
mod new_face_tests;
#[cfg(test)]
mod not_tests;
mod opening;
mod pivot;
#[cfg(test)]
mod pivot_tests;
mod prefab;
mod print;
mod reach;
#[cfg(test)]
mod reach_tests;
mod redirects;
#[cfg(test)]
mod redirects_tests;
mod refs;
#[cfg(test)]
mod refs_order_tests;
#[cfg(test)]
mod refs_recipe_tests;
#[cfg(test)]
mod refs_scope_tests;
#[cfg(test)]
mod refs_tests;
mod remove;
#[cfg(test)]
mod remove_tests;
mod rename_texture;
#[cfg(test)]
mod rename_texture_prefab_tests;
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

use std::fmt::Write as _;
use std::path::PathBuf;

use super::args::Args;
use super::found::{exactly_one, find_all, read_words};
use super::input::Input;
use super::refusal::{NOTHING_WRITTEN, Refusal, usage};
use crate::map::document::NodeId;
use crate::map::editor::{self, Detector};
use crate::map::git::Stops;
use crate::map::index::Index;
use crate::map::lost_write;
use crate::map::output::{Failure, Output};
use crate::map::view::ObjectId;

use chain::{Chain, How};
pub(in crate::map::verbs) use face::COMMANDS as FACE_COMMANDS;
pub(in crate::map::verbs) use linked::Links;
use opening::{Map, Opening, open};
pub(crate) use prefab::extract::Takes;
use session::{Notes, Session};
pub(crate) use written::{record_rewrite, record_write};

/// Every verb that writes a map but `merge-brushes`, for dispatch and help.
/// `new` and `merge` live beside this module: neither edits an open map.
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
    "place",
    "extract",
    "update-prefabs",
    "merge",
    "protect",
    "unprotect",
    "retexture",
    "rename-texture",
    "face",
    "brush",
    "push",
    "clip",
    "carve",
    "intersect",
    "apply",
];

/// What a run reaches outside the map: where lost-write records live, how
/// it asks whether TrenchBroom runs, the `prl-build` `leaks` runs when no
/// `--prl-build` names one, and the maps git is stopped over. Tests pass
/// their own.
pub(crate) struct Seams<'a> {
    pub(crate) cache: Option<PathBuf>,
    pub(crate) detector: &'a dyn Detector,
    /// `None` finds it beside this tool.
    pub(crate) prl_build: Option<PathBuf>,
    pub(crate) stops: Stops,
}

impl Seams<'static> {
    /// The user's cache, the host's process list and the tool's own
    /// `prl-build`.
    pub(crate) fn system() -> Self {
        Self {
            cache: lost_write::cache_root(),
            detector: &editor::System,
            prl_build: None,
            stops: Stops::default(),
        }
    }
}

/// The options each edit verb takes besides `--json`, `--help` and `--all`.
pub(in crate::map::verbs) fn switches(verb: &str) -> &'static [&'static str] {
    match verb {
        "set" | "add" => &["--dry-run", "--undeclared", "--force-lock", "--with-refs"],
        "clone" => &["--dry-run", "--force-lock", "--linked"],
        "protect" => &["--dry-run", "--undeclared", "--force-lock"],
        "extract" => &["--dry-run", "--force-lock", "--overwrite", "--adopt"],
        "update-prefabs" => &["--dry-run", "--force-lock", "--overwrite"],
        // Every other flag belongs to a line of the recipe.
        "apply" => &["--dry-run"],
        "rotate" | "mirror" | "retexture" | "rename-texture" | "face" | "brush" | "push"
        | "clip" | "carve" | "intersect" | "group" | "layer" | "put" | "ungroup" | "unlink"
        | "place" | "unprotect" => &["--dry-run", "--force-lock"],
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
        "place" => &["--resolve", "--at", "--rotate", "--grid"],
        "extract" => &["--resolve", "--name", "--pivot"],
        "layer" => &["--resolve", "--name"],
        "put" => &["--resolve", "--into"],
        "face" => &["--resolve", "--wrap"],
        "push" => &["--resolve", "--by", "--grid"],
        "clip" => &["--resolve", "--keep", "--grid", "--texture"],
        "carve" | "intersect" => &["--resolve", "--cutter", "--grid", "--texture"],
        "apply" => &[],
        _ => &["--resolve"],
    }
}

/// The options whose value selects an object.
const OPTION_TERMS: &[&str] = &["--resolve", "--into", "--cutter"];

/// Run one edit verb.
pub(in crate::map::verbs) fn execute(
    verb: &str,
    mut args: Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    match verb {
        "rename-texture" => return rename_texture::rename_texture(&args, seams),
        "update-prefabs" => return prefab::update::update_prefabs(&args, seams),
        "apply" => return apply::apply(&args, seams),
        _ => {}
    }
    let map = Map::named(args.take_map(verb));
    if verb == "extract" {
        return prefab::extract::extract(&args, &map, seams);
    }
    let (step, read) = plan(verb, &args, &map)?.close()?;
    let (opened, opening) = map.read().expect("the verb read the map");
    let mut chain = Chain::of_one(opening, read);
    chain.take(None, step);
    chain.finish(opened, &How::of(&args), seams, None)
}

/// Plan one edit verb's work on `map`. `args` holds the words without the map.
fn plan<'a>(verb: &str, args: &Args, map: &'a Map<'_>) -> Result<Session<'a>, Refusal> {
    // `brush` and `face` refuse a wrong shape or command first.
    if !matches!(verb, "brush" | "face") {
        map.needed_by(verb)?;
    }
    let session = match verb {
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
        "protect" => prefab::protect::protect(args, map),
        "unprotect" => prefab::protect::unprotect(args, map),
        "place" => prefab::place::place(args, map),
        "retexture" => retexture::retexture(args, map),
        "face" => face::face(args, map),
        "brush" => brush::brush(args, map),
        "push" => reshape::push::push(args, map),
        "clip" => reshape::cut::clip(args, map),
        "carve" => reshape::cut::carve(args, map),
        "intersect" => reshape::cut::intersect(args, map),
        _ => Err(usage(format!("unknown map command `{verb}`"))),
    };
    session.map(|mut session| {
        session.common.takes_refs = switches(verb).contains(&"--with-refs");
        session
    })
}

/// The objects `terms` select: one, or any number with `--all` or by
/// descriptors that each name one. `all` is `None` for an option's value,
/// which takes one object. With them, a note for each `not:` term that left
/// nothing out.
pub(super) fn select(
    input: &Input,
    index: &Index<'_>,
    terms: &[String],
    all: Option<bool>,
) -> Result<(Vec<ObjectId>, Vec<String>), Refusal> {
    let indices = std::slice::from_ref(index);
    let words = read_words(input, indices, terms)?;
    let found = find_all(input, indices, &words)?;
    exactly_one(input, indices, &found, terms, all)?;
    let objects = found.objects.into_iter().map(|(_, object)| object);
    Ok((objects.collect(), found.idle))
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
    let mut message = NOTHING_WRITTEN.to_string();
    for problem in problems {
        let _ = write!(message, "\n  {problem}");
    }
    Refusal::failure(Some(input.typed.clone()), Failure::Refused(message))
}
