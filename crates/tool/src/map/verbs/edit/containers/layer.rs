//! `layer`: a new, empty layer after the others, for `put` to fill.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::super::group_ids::GroupIds;
use super::super::set::unwritable;
use super::super::{Map, Session};
use crate::map::edit::ids::{SORT_INDEX_KEY, next_sort_index};
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::containers::{GROUP_CLASS, ID_KEY, TB_NAME_KEY, TYPE_KEY};

pub(in crate::map::verbs::edit) fn layer<'a>(
    args: &Args,
    map: &'a Map,
) -> Result<Session<'a>, Refusal> {
    let rest = args.positionals.clone();
    if let Some(word) = rest.first() {
        return Err(usage(format!(
            "layer makes an empty layer and takes no selection; `{word}` is one word too many. \
             Fill the layer with `put <term>… --into layer:<name>`"
        )));
    }
    let name = typed_name(args, "layer")?;
    let opening = map.open()?;
    let mut session = Session::new(opening, args);
    let mut ids = GroupIds::of(&session);
    match ids.next("new layer") {
        Ok(id) => {
            let mut properties = vec![
                ("classname".to_string(), GROUP_CLASS.to_string()),
                (TYPE_KEY.to_string(), "_tb_layer".to_string()),
                (TB_NAME_KEY.to_string(), name),
                (ID_KEY.to_string(), id.to_string()),
            ];
            if let Some(index) = next_sort_index(&session.index.view, |_| true) {
                properties.push((SORT_INDEX_KEY.to_string(), index.to_string()));
            }
            let entity = session.run.doc.new_entity(properties);
            session.run.insert_entity(usize::MAX, entity);
        }
        Err(reason) => session.problems.push(reason),
    }
    Ok(session)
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
