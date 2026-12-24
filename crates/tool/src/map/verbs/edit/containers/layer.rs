//! `layer`: a new, empty layer after the others, for `put` to fill.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::BTreeSet;

use super::super::group_ids::GroupIds;
use super::super::set::unwritable;
use super::super::{Seams, Session, open, path_and_rest};
use crate::map::output::Output;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::View;
use crate::map::view::containers::{GROUP_CLASS, ID_KEY, TB_NAME_KEY, TYPE_KEY};

/// The layer's place in TrenchBroom's list.
const SORT_INDEX_KEY: &str = "_tb_layer_sort_index";

pub(in crate::map::verbs::edit) fn layer(
    args: &Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    let (path, rest) = path_and_rest(args, "layer")?;
    if let Some(word) = rest.first() {
        return Err(usage(format!(
            "layer makes an empty layer and takes no selection; `{word}` is one word too many. \
             Fill the layer with `put <term>… --into layer:<name>`"
        )));
    }
    let name = typed_name(args, "layer")?;
    let opening = open(&path)?;
    let mut session = Session::new(&opening, args);
    let mut ids = GroupIds::of(&session.run.doc, &opening.opened.text);
    match ids.next("new layer") {
        Ok(id) => {
            let mut properties = vec![
                ("classname".to_string(), GROUP_CLASS.to_string()),
                (TYPE_KEY.to_string(), "_tb_layer".to_string()),
                (TB_NAME_KEY.to_string(), name),
                (ID_KEY.to_string(), id.to_string()),
            ];
            if let Some(index) = next_sort_index(&session.index.view) {
                properties.push((SORT_INDEX_KEY.to_string(), index.to_string()));
            }
            let entity = session.run.doc.new_entity(properties);
            session.run.insert_entity(usize::MAX, entity);
        }
        Err(reason) => session.problems.push(reason),
    }
    session.finish(seams)
}

/// The name `--name` gives a new group or layer. TrenchBroom drops one whose
/// name is blank.
pub(super) fn typed_name(args: &Args, verb: &str) -> Result<String, Refusal> {
    let name = args
        .value("--name")
        .ok_or_else(|| usage(format!("{verb} needs --name <name>")))?;
    if name.trim().is_empty() {
        return Err(usage(format!(
            "--name is blank, and TrenchBroom drops a {verb} with a blank name"
        )));
    }
    if let Some(reason) = unwritable(name) {
        return Err(usage(format!("--name `{name}`: {reason}")));
    }
    Ok(name.to_string())
}

/// The sort index of a layer after all others: one past the last, or 0 for
/// the first. `None` when a layer has no index TrenchBroom keeps: it puts
/// those after every layer that has one, in file order, so only a new layer
/// without one still comes last.
fn next_sort_index(view: &View<'_>) -> Option<i32> {
    let mut taken = BTreeSet::new();
    for source in view.layers.iter().filter_map(|layer| layer.source) {
        let index = view.document.entities[source]
            .property(SORT_INDEX_KEY)
            .and_then(parse_sort_index)?;
        if !taken.insert(index) {
            return None;
        }
    }
    match taken.last() {
        Some(last) => last.checked_add(1).filter(|&next| next < i32::MAX),
        None => Some(0),
    }
}

/// A sort index as TrenchBroom parses it, any trailing text ignored. `None`
/// for one it replaces on load: below 0, or the largest `int`.
fn parse_sort_index(text: &str) -> Option<i32> {
    let rest = text.trim_start();
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    rest[..digits]
        .parse()
        .ok()
        .filter(|&index| index < i32::MAX)
}
