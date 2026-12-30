//! The judgement on the last map: which references a run's renames and
//! removals leave broken, which edit answers for each, and what the run says
//! of the rest.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use super::carried::{carriers, values};
use super::fault::{Fault, Maps};
use super::names::Names;
use super::settled::{First, states};
use super::{Did, Loss, Settled};
use crate::map::document::{Entity, NodeId};
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::meta::NAME_KEY;
use crate::map::query::refs::{ScriptLines, TAGS_KEY, script_line, scripts_for};
use crate::map::references::{Id, Naming, Reach, Reads, References, naming};
use crate::map::verbs::edit::chain::Lineage;
use crate::map::verbs::edit::redirects::listed;
use crate::map::verbs::edit::session::Notes;

const SEAM_CLASS: &str = "level_seam";

/// What [`judge`] reads.
pub(in crate::map::verbs::edit) struct Judged<'j> {
    pub(in crate::map::verbs::edit) map: &'j Path,
    pub(in crate::map::verbs::edit) before: &'j Index<'j>,
    pub(in crate::map::verbs::edit) after: &'j Index<'j>,
    pub(in crate::map::verbs::edit) definitions: &'j Definitions,
    /// Every reference of the last map.
    pub(in crate::map::verbs::edit) now: &'j References,
    /// What each reference first reached.
    pub(in crate::map::verbs::edit) settled: &'j Settled,
    pub(in crate::map::verbs::edit) losses: &'j [Loss],
    /// The references a prefab instance's protected values decide, which
    /// `prefab::values` judges.
    pub(in crate::map::verbs::edit) by_values: &'j HashSet<Id>,
    /// What each copy the run made is a copy of.
    pub(in crate::map::verbs::edit) copied: &'j Lineage,
}

/// Judge the last map: a problem for each edit over the references it broke,
/// and over those the run made to a name it took; with a note on every other
/// value that holds a lost token, and a warning for each script that names
/// one nothing carries. A reference that found nothing in the first map
/// either is the author's, and passes.
pub(in crate::map::verbs::edit) fn judge(judged: &Judged<'_>, notes: &mut Notes) -> Vec<String> {
    let losses = judged.losses;
    if losses.is_empty() {
        return Vec::new();
    }
    let names = Names::new(judged.before, judged.after);
    let (first, last) = (judged.before.view.document, judged.after.view.document);
    let maps = Maps::new(first, last, judged.definitions, judged.copied, &names);
    let answering = Answering::of(losses);
    let mut left: Vec<Left> = losses.iter().map(|_| Left::default()).collect();
    let mut told: HashSet<&Id> = HashSet::new();
    for (id, held) in judged.settled.stated(last) {
        if judged.by_values.contains(id) {
            told.insert(id);
            continue;
        }
        let Some(reach) = judged.comes_to(id, held.reads).filter(|_| !held.made) else {
            continue;
        };
        let Some(fault) = maps.fault(id, held, &reach) else {
            continue;
        };
        let Some(place) = answering.of_fault(fault, id, held) else {
            continue;
        };
        told.insert(id);
        let (left, from) = (&mut left[place], maps.last(id.from));
        let reference = names.reference(judged.settled, from, id, &reach);
        left.broken.push(reference);
        left.mends.push(names.mend(from, &losses[place], id));
        let targets = held.reach().targets();
        left.reached.extend(targets);
        // Whether each took the same new name.
        let shared = losses[place].renamed_to().is_none_or(|new| {
            let mut standing = targets.iter().filter_map(|&target| maps.last(target));
            standing.all(|target| held.reads.answered(target, new))
        });
        if !shared && !held.reads.names_one() {
            left.parted.extend(targets);
        }
        if !losses[place].takes_refs {
            left.renames.extend(targets.iter().filter_map(|&target| {
                let word = given(maps.last(target)?, held.reads);
                Some(format!("`set {} {word} --with-refs`", names.of(target)))
            }));
        }
    }

    let gone = answering.tokens.iter().copied();
    let gone: HashSet<&str> = gone.collect();
    let lost = LostTokens {
        carried: carriers(first, &gone),
        carries: carriers(last, &gone),
        values: values(last, &gone),
        naming: naming(last, judged.definitions, &gone),
    };
    let mut scripts = BTreeMap::new();
    // The rename guard proceeds without the mod-script warnings when the
    // manifest does not read; `map refs` and `trenchbroom install` refuse it.
    let _ = scripts_for(judged.map, judged.before, &mut scripts);
    let scripts = ScriptLines::read(&scripts);
    for &token in &answering.tokens {
        judged.other_values(token, &lost, &answering, &names, notes);
        if lost.carries.contains_key(token) {
            continue;
        }
        let of_token = || answering.took(token).map(|place| &losses[place]);
        let rows = scripts.matches(token);
        if !rows.is_empty() {
            let owners = names.owners(of_token().flat_map(|loss| &loss.owners));
            let owners = owners.join(", ");
            notes.warnings.extend(rows.iter().map(|row| {
                format!(
                    "warning: script {} still names `{token}`, which {owners} no longer carries",
                    script_line(row)
                )
            }));
        }
        // The last edit to take it answers for what the run made name it,
        // on a line before or after.
        if let Some(place) = answering.took(token).next_back() {
            for id in judged.made(token, &lost, &losses[place], &maps) {
                if told.contains(&id) {
                    continue;
                }
                let from = maps.last(id.from);
                let made = names.reference(judged.settled, from, &id, &Reach::Missing);
                left[place].made.push(made);
            }
        }
    }
    losses
        .iter()
        .zip(&left)
        .filter(|(_, left)| !(left.broken.is_empty() && left.made.is_empty()))
        .map(|(loss, left)| loss.problem(&names, left))
        .collect()
}

/// The name or tags `entity` gives a key that reads `reads`, as `set` takes
/// them.
fn given(entity: &Entity, reads: Reads) -> String {
    let key = if reads.names_one() {
        NAME_KEY
    } else {
        TAGS_KEY
    };
    let value = entity.property(key).unwrap_or_default();
    shell_word(&format!("{key}={value}")).into_owned()
}

/// Which edit answers for a token.
struct Answering<'l> {
    losses: &'l [Loss],
    /// The edits that took each, in order.
    lost: HashMap<&'l str, Vec<usize>>,
    /// Those that gave each name.
    took: HashMap<&'l str, Vec<usize>>,
    /// Each token some entity lost, in order.
    tokens: Vec<&'l str>,
}

impl<'l> Answering<'l> {
    fn of(losses: &'l [Loss]) -> Self {
        let mut answering = Self {
            losses,
            lost: HashMap::new(),
            took: HashMap::new(),
            tokens: Vec::new(),
        };
        let mut seen = HashSet::new();
        for (place, loss) in losses.iter().enumerate() {
            let token = loss.token.as_str();
            let of = match loss.did {
                Did::Took => &mut answering.took,
                Did::Lost { .. } => &mut answering.lost,
            };
            of.entry(token).or_default().push(place);
            if loss.did != Did::Took && !loss.spawned && seen.insert(token) {
                answering.tokens.push(token);
            }
        }
        answering
    }

    /// The edits that took `token` from what carried it.
    fn took(&self, token: &str) -> impl DoubleEndedIterator<Item = usize> {
        let lost = self.lost.get(token).map_or(&[][..], Vec::as_slice);
        let lost = lost.iter().copied();
        lost.filter(|&place| !self.losses[place].spawned)
    }

    /// The last edit that did what broke the reference `id`.
    fn of_fault(&self, fault: Fault, id: &Id, held: &First) -> Option<usize> {
        let owns = |place: &usize, nodes: &[NodeId]| {
            let mut owners = self.losses[*place].owners.iter();
            owners.any(|(owner, _)| nodes.contains(owner))
        };
        if let Fault::Took(node) = fault {
            let took = self.took.get(id.token.as_str())?;
            return took.iter().copied().rfind(|place| owns(place, &[node]));
        }
        let targets = held.reach().targets();
        let of_token = |(token, places): (&&str, &Vec<usize>)| {
            let mut places = places.iter().copied();
            held.said(token)
                .then(|| places.rfind(|place| owns(place, targets)))?
        };
        // Else a rewrite took it along with another reference its value
        // states, as a node of two movers.
        let rewrote = || {
            self.losses
                .iter()
                .rposition(|loss| loss.with_refs && loss.renamed_to() == Some(id.token.as_str()))
        };
        self.lost.iter().filter_map(of_token).max().or_else(rewrote)
    }
}

/// What the maps say of the tokens a run took.
struct LostTokens<'l> {
    /// What carried each in the first map.
    carried: HashMap<&'l str, Vec<NodeId>>,
    /// What does in the last.
    carries: HashMap<&'l str, Vec<NodeId>>,
    /// Each value of the last that holds it, and each key that names it.
    values: HashMap<&'l str, Vec<(&'l Entity, &'l str, &'l str)>>,
    naming: HashMap<&'l str, Vec<Naming<'l>>>,
}

impl Judged<'_> {
    /// What a reference comes to in the last map.
    fn comes_to(&self, id: &Id, reads: Reads) -> Option<Reach> {
        match self.now.get(id) {
            Some(now) => Some(now.reach.clone()),
            // Nothing carries what a key found by text alone states. Of
            // another, the mover of the node or the key's own meaning is gone.
            None => reads.by_text().then_some(Reach::Missing),
        }
    }

    /// The references to `token`, which `loss` took and nothing carries, that
    /// the run made.
    fn made(&self, token: &str, lost: &LostTokens<'_>, loss: &Loss, maps: &Maps<'_>) -> Vec<Id> {
        let mut owners = loss.owners.iter();
        let seam = owners.any(|(owner, _)| {
            let owner = maps.read(*owner).or_else(|| maps.last(*owner));
            owner.is_some_and(|owner| owner.classname() == SEAM_CLASS)
        });
        let mut made = Vec::new();
        for &(from, key, reads) in lost.naming.get(token).into_iter().flatten() {
            let id = Id {
                from: from.id,
                key: key.to_string(),
                token: token.to_string(),
                mover: None,
            };
            // A `checkpoint` may be a script's.
            if reads == Reads::Checkpoint && !seam || states(maps.read(from.id), &id) {
                continue;
            }
            if reads != Reads::Node {
                made.push(id);
                continue;
            }
            // A node is one of each mover its command drives.
            let now = self.now.iter().map(|now| &now.id);
            let nodes =
                now.filter(|now| (now.from, &now.key, &now.token) == (id.from, &id.key, &id.token));
            made.extend(nodes.cloned());
        }
        made
    }

    /// Note each value of the last map that holds a token an edit took and
    /// is no reference to it, and each reference to a tag that lost one of
    /// several that carry it.
    fn other_values(
        &self,
        token: &str,
        lost: &LostTokens<'_>,
        answering: &Answering<'_>,
        names: &Names<'_>,
        notes: &mut Notes,
    ) {
        let carried = lost.carried.get(token);
        // What carried it at the start carries it again: nothing was lost.
        if carried.is_some() && carried == lost.carries.get(token) {
            return;
        }
        let stated = lost.naming.get(token).map_or(&[][..], Vec::as_slice);
        let refers: HashSet<(NodeId, &str)> = stated
            .iter()
            .map(|(from, key, _)| (from.id, *key))
            .collect();
        // A classname is never a name; one line says how many.
        let mut classnames = 0;
        let mut others = Vec::new();
        for &(entity, key, value) in lost.values.get(token).into_iter().flatten() {
            if key == "classname" {
                classnames += 1;
            } else if !refers.contains(&(entity.id, key)) {
                let from = names.of(entity.id);
                others.push(format!("left {from}: {key} = {value} (not a reference)"));
            }
        }
        if classnames > 0 {
            notes.notes.push(format!(
                "left {classnames} classname value(s) `{token}` (not a reference)"
            ));
        }
        notes.notes.extend(others);
        let owners: HashSet<NodeId> = answering
            .took(token)
            .flat_map(|place| &self.losses[place].owners)
            .map(|(owner, _)| *owner)
            .collect();
        for &(from, key, reads) in stated {
            let id = Id {
                from: from.id,
                key: key.to_string(),
                token: token.to_string(),
                mover: None,
            };
            // `redirects` tells of one the run rewrote.
            if reads.names_one() || self.settled.rewritten(&id).is_some() {
                continue;
            }
            let (Some(was), Some(now)) = (self.settled.reach(&id), self.now.get(&id)) else {
                continue;
            };
            let was = was.targets();
            if !was.iter().any(|was| owners.contains(was)) {
                continue;
            }
            let mut now = now.reach.targets().iter();
            if let Some(&still) = now.find(|now| was.contains(now)) {
                let value = from.property(key).unwrap_or_default();
                notes.notes.push(format!(
                    "left {}: {key} = {value}: `{token}` is still carried by {}",
                    names.of(from.id),
                    names.of(still)
                ));
            }
        }
    }
}

/// References one edit leaves broken, each a line of the refusal.
#[derive(Default)]
struct Left {
    /// Those it broke.
    broken: Vec<String>,
    /// For each, the command that has it name what is there after the edit.
    mends: Vec<String>,
    /// What they reached.
    reached: Vec<NodeId>,
    /// Of that, what one tag reached and no one tag does now.
    parted: Vec<NodeId>,
    /// Where the verb takes no `--with-refs`, the `set` of each new name that
    /// does.
    renames: Vec<String>,
    /// Those the run made.
    made: Vec<String>,
}

impl Loss {
    /// The refusal over what `left` lists.
    fn problem(&self, names: &Names<'_>, left: &Left) -> String {
        let token = &self.token;
        let mut problem = match self.line {
            Some(line) => format!("line {line}: "),
            None => String::new(),
        };
        let owners = self.owners_of(names, left).join(", ");
        let _ = match &self.did {
            Did::Lost {
                renamed_to: Some(new),
            } => write!(
                problem,
                "renaming `{token}` to `{new}` on {owners} leaves map references naming it"
            ),
            Did::Lost { renamed_to: None } => write!(
                problem,
                "{owners} no longer carries `{token}`, and map references still name it"
            ),
            Did::Took => write!(
                problem,
                "naming {owners} `{token}` takes map references from what they reached, {}",
                listed(&once_each(&left.reached), |node| names.of(node))
            ),
        };
        for reference in left.broken.iter().chain(&left.made) {
            let _ = write!(problem, "\n    {reference}");
        }
        if !left.broken.is_empty() {
            problem.push_str("\n    ");
            problem.push_str(&self.way_out(names, left));
        }
        if !left.made.is_empty() {
            let _ = write!(
                problem,
                "\n    the recipe itself made {}: name there what the map still holds",
                left.made.join(", ")
            );
        }
        problem
    }

    /// Of the entities that lost the name, those a broken reference had; all
    /// of them where it had none, but went along with one that did.
    fn owners_of(&self, names: &Names<'_>, left: &Left) -> Vec<String> {
        let had = |owner: &&(NodeId, String)| left.reached.contains(&owner.0);
        let some = self.did != Did::Took && self.owners.iter().any(|owner| had(&owner));
        names.owners(self.owners.iter().filter(|owner| !some || had(owner)))
    }

    fn way_out(&self, names: &Names<'_>, left: &Left) -> String {
        let mends = || left.mends.join(" and ");
        let new = match &self.did {
            Did::Took => {
                let first = left.reached.first().map(|&node| names.of(node));
                return format!(
                    "give it another name, or first `set {} name=<another> --with-refs`",
                    first.unwrap_or_default()
                );
            }
            Did::Lost { renamed_to: None } if self.rebuilds => {
                return format!(
                    "keep the name in the prefab, or {} first, so that nothing names it",
                    mends()
                );
            }
            Did::Lost { renamed_to: None } if self.with_refs => {
                return "--with-refs rewrites a rename's references, never a drop's".to_string();
            }
            Did::Lost { renamed_to: None } => {
                return "change or remove them in the same run, or keep the name".to_string();
            }
            Did::Lost {
                renamed_to: Some(new),
            } => new,
        };
        if self.rebuilds {
            return format!(
                "keep the name in the prefab, or {} first, which names `{new}` there",
                mends()
            );
        }
        if !left.parted.is_empty() {
            let reached = listed(&once_each(&left.parted), |node| names.of(node));
            return format!(
                "--with-refs follows a tag only where all it reached take the same new one: give \
                 {reached} one tag in one run, or have these name another"
            );
        }
        if self.with_refs {
            return format!(
                "--with-refs would not keep them on what they reached: give it a name nothing \
                 else there has, or rename every node they name to `{new}` in one `set --all`"
            );
        }
        if self.takes_refs {
            return "pass --with-refs to rewrite them".to_string();
        }
        let mut renames: Vec<&str> = Vec::new();
        for rename in &left.renames {
            if !renames.contains(&rename.as_str()) {
                renames.push(rename);
            }
        }
        format!("first {}, which rewrites them", renames.join(" and "))
    }
}

fn once_each(nodes: &[NodeId]) -> Vec<NodeId> {
    let mut seen = HashSet::new();
    let nodes = nodes.iter().copied();
    nodes.filter(|&node| seen.insert(node)).collect()
}
