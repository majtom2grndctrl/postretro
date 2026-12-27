//! One write of some units of a map, judged as any edit's is, and the search
//! for the units that can be written where some cannot.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, HashMap};

use super::super::super::chain::Chain;
use super::super::super::group_ids::GroupIds;
use super::super::super::session::Notes;
use super::super::super::{Opening, Session};
use super::super::contents::Ids;
use super::super::instance::{Keeps, fresh};
use super::super::rebuild::{Rebuild, counterparts, rebuild};
use super::super::twins::standing;
use super::told::{self, Told};
use super::units::{Act, Unit};
use crate::map::document::NodeId;
use crate::map::merge::linked::Motion;
use crate::map::prefab::Source;
use crate::map::verbs::args::Args;
use crate::map::view::containers::TB_NAME_KEY;
use crate::map::view::{ObjectId, View};

/// A unit to write.
pub(super) struct Job<'j> {
    pub(super) unit: &'j Unit,
    pub(super) act: Act,
    pub(super) source: &'j Source,
}

/// What became of a unit.
pub(super) enum Did {
    /// It held all it should.
    Nothing,
    Renamed,
    Rebuilt(Told),
    /// The instance around it was rebuilt without it.
    Gone,
    /// Left as it was, and why.
    Left(Vec<String>),
}

/// Why a write came to nothing.
enum Fault {
    /// Reasons some units have of their own, by job.
    Of(Vec<(usize, Vec<String>)>),
    /// What the finished map has against it, whichever units did it.
    Map(Vec<String>),
}

/// A map as its units were written so far.
pub(super) struct Written {
    /// `None` where none was.
    pub(super) last: Option<Opening>,
    pub(super) notes: Notes,
    /// By job.
    pub(super) did: Vec<Did>,
}

/// Write each of `jobs` that nothing speaks against, in the map `first`.
///
/// All go in one write, since two may pass only together. What the finished
/// map refuses is halved until a unit refuses alone; those are tried again
/// once others are written, which may be what they waited for.
pub(super) fn write(first: &Opening, jobs: &[Job<'_>], args: &Args) -> Written {
    let mut written = Written {
        last: None,
        notes: Notes::default(),
        did: jobs.iter().map(|_| Did::Left(Vec::new())).collect(),
    };
    let mut waiting = by_depth(first, jobs);
    loop {
        let mut progress = false;
        let mut refused: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (depth, level) in std::mem::take(&mut waiting) {
            let mut sets = vec![level];
            while let Some(mut set) = sets.pop() {
                let standing = written.last.as_ref().unwrap_or(first);
                set.retain(|&at| {
                    let view = View::of(standing.document());
                    let there = groups_of(&view, jobs[at].unit).next().is_some();
                    if !there {
                        written.did[at] = Did::Gone;
                    }
                    there
                });
                if set.is_empty() {
                    continue;
                }
                match attempt(standing, jobs, &set, args) {
                    Ok(done) => {
                        for (at, did) in done.did {
                            written.did[at] = did;
                        }
                        written.notes.notes.extend(done.notes.notes);
                        written.notes.warnings.extend(done.notes.warnings);
                        written.last = Some(done.last);
                        progress = true;
                    }
                    Err(Fault::Of(faults)) => {
                        set.retain(|at| !faults.iter().any(|(fault, _)| fault == at));
                        for (at, reasons) in faults {
                            written.did[at] = Did::Left(reasons);
                        }
                        sets.push(set);
                    }
                    Err(Fault::Map(problems)) if set.len() == 1 => {
                        written.did[set[0]] = Did::Left(problems);
                        refused.entry(depth).or_default().push(set[0]);
                    }
                    Err(Fault::Map(_)) => {
                        let rest = set.split_off(set.len() / 2);
                        sets.push(rest);
                        sets.push(set);
                    }
                }
            }
        }
        if !progress || refused.is_empty() {
            return written;
        }
        waiting = refused;
    }
}

/// The jobs by how many others stand around each: what holds an instance may
/// be rebuilt without it.
fn by_depth(first: &Opening, jobs: &[Job<'_>]) -> BTreeMap<usize, Vec<usize>> {
    let view = View::of(first.document());
    let mut levels: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (at, job) in jobs.iter().enumerate() {
        let inside = |group: usize| {
            let mut around = view.enclosing_groups(ObjectId::Group(group));
            around.any(|around| {
                let mut copies = jobs.iter().flat_map(|job| &job.unit.link.copies);
                copies.any(|copy| copy.group == around)
            })
        };
        let copies = job.unit.link.copies.iter();
        let depth = copies
            .filter(|copy| inside(copy.group))
            .map(|copy| view.enclosing_groups(ObjectId::Group(copy.group)).count())
            .max();
        levels.entry(depth.unwrap_or(0)).or_default().push(at);
    }
    levels
}

/// The copies of `unit` that `view` still holds: the place of each among
/// them, and its group.
fn groups_of<'v>(view: &'v View<'_>, unit: &'v Unit) -> impl Iterator<Item = (usize, usize)> + 'v {
    let nodes = unit.nodes.iter().enumerate();
    nodes.filter_map(|(at, &node)| match view.object_at(node) {
        Some(ObjectId::Group(group)) => Some((at, group)),
        _ => None,
    })
}

struct Done {
    last: Opening,
    notes: Notes,
    did: Vec<(usize, Did)>,
}

/// A copy of a unit in the map an attempt reads.
struct Held {
    group: usize,
    node: NodeId,
    on: usize,
    frame: Motion,
}

/// Write the jobs of `set` in the map `standing` holds.
fn attempt(
    standing: &Opening,
    jobs: &[Job<'_>],
    set: &[usize],
    args: &Args,
) -> Result<Done, Fault> {
    let mut session = Session::new(standing, args);
    session.common.rebuilds = true;
    let mut faults: Vec<(usize, Vec<String>)> = Vec::new();
    let mut held: Vec<Vec<Held>> = Vec::new();
    for &at in set {
        match copies(&mut session, &jobs[at]) {
            Ok(copies) => held.push(copies),
            Err(reasons) => faults.push((at, reasons)),
        }
    }
    if !faults.is_empty() {
        return Err(Fault::Of(faults));
    }

    let mut ids = GroupIds::of(&session);
    let mut cuts = Vec::new();
    for (&at, copies) in set.iter().zip(&held) {
        match rewritten(&mut session, &mut ids, &jobs[at], copies) {
            Ok(cut) => cuts.push(cut),
            Err(reasons) => faults.push((at, reasons)),
        }
    }
    if !faults.is_empty() {
        return Err(Fault::Of(faults));
    }

    let (step, read) = session.settled().map_err(Fault::Map)?;
    let updated = held.iter().flatten().map(|copy| copy.node);
    let mut chain = Chain::of_one(standing, read).updating(updated);
    chain.take(None, step);
    let (last, notes) = chain.judged().map_err(Fault::Map)?;

    let (before, after) = (View::of(standing.document()), View::of(last.document()));
    let mut did = Vec::new();
    for ((&at, copies), cuts) in set.iter().zip(&held).zip(cuts) {
        let job = &jobs[at];
        let nodes: Vec<NodeId> = copies.iter().map(|copy| copy.node).collect();
        let name = |view: &View<'_>, node: NodeId| match view.object_at(node) {
            Some(ObjectId::Group(group)) => Some(view.groups[group].name.clone()),
            _ => None,
        };
        let renamed = |&&node: &&NodeId| name(&before, node) != name(&after, node);
        did.push((
            at,
            match job.act {
                Act::Rename if nodes.iter().any(|node| renamed(&node)) => Did::Renamed,
                Act::Rename => Did::Nothing,
                Act::Rebuild => {
                    let mut told = told::of(&before, &after, &nodes, job, &last);
                    told.cuts = cuts;
                    Did::Rebuilt(told)
                }
            },
        ));
    }
    Ok(Done { last, notes, did })
}

/// The copies of a job as the session reads them, once none is where no edit
/// may write or could not reach each alike.
fn copies(session: &mut Session<'_>, job: &Job<'_>) -> Result<Vec<Held>, Vec<String>> {
    let view = &session.index.view;
    let found: Vec<(usize, usize)> = groups_of(view, job.unit).collect();
    let mut reasons: Vec<String> = Vec::new();
    let mut say = |reason: String| {
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    };
    let name = job.name();
    let behind = |group: usize| view.groups[group].name != name;
    let writes = job.act == Act::Rebuild || found.iter().any(|&(_, group)| behind(group));
    if writes {
        for &(_, group) in &found {
            let around = view.enclosing_groups(ObjectId::Group(group));
            for held in std::iter::once(group).chain(around) {
                if let Err(reason) = session.links.touch_instance(view.document, held) {
                    say(reason);
                }
            }
        }
    }
    let mut held = Vec::new();
    for &(at, group) in &found {
        let node = job.unit.nodes[at];
        match standing(view, group) {
            Some(frame) => held.push(Held {
                group,
                node,
                on: job.unit.on[at],
                frame,
            }),
            None => say(format!(
                "the place of {} does not read",
                session.describe(ObjectId::Group(group))
            )),
        }
    }
    if writes {
        for &(_, group) in &found {
            session.lock(ObjectId::Group(group));
        }
        reasons.append(&mut session.problems);
    }
    match reasons.is_empty() {
        true => Ok(held),
        false => Err(reasons),
    }
}

/// Write `copies` as the job asks, and say which links that cuts.
fn rewritten(
    session: &mut Session<'_>,
    ids: &mut GroupIds<'_>,
    job: &Job<'_>,
    copies: &[Held],
) -> Result<Vec<told::Cut>, Vec<String>> {
    let one = |reason: String| vec![reason];
    let name = job.name();
    let mut cuts = Vec::new();
    let mut links = HashMap::new();
    let prefab = View::of(&job.source.document);
    if job.act == Act::Rebuild {
        (links, cuts) = inner_links(&session.index.view, &prefab, copies, ids);
    }
    for copy in copies {
        session
            .run
            .set_key(copy.node, TB_NAME_KEY, &name)
            .map_err(one)?;
        if job.act == Act::Rename {
            continue;
        }
        let named = session.describe(ObjectId::Group(copy.group));
        let mut inner = |own: usize, stood: Option<(u64, Option<&str>)>| -> Result<Ids, String> {
            let link = links[&(copy.on, own)].clone();
            let id = match stood {
                Some((id, _)) => id,
                None => fresh(ids)?.0,
            };
            Ok((id, link))
        };
        let how = Rebuild {
            node: copy.node,
            frame: copy.frame,
            keeps: Keeps::Protected,
            ids: &mut inner,
            named: Some(&named),
        };
        rebuild(session, &prefab, how).map_err(one)?;
    }
    let problems = std::mem::take(&mut session.problems);
    match problems.is_empty() {
        true => Ok(cuts),
        false => Err(problems),
    }
}

/// The link id of each group of `prefab` in the copies on each link: the one
/// it holds there, or a new one where that ties it to anything but its
/// counterparts, which cuts the link.
fn inner_links(
    view: &View<'_>,
    prefab: &View<'_>,
    copies: &[Held],
    ids: &mut GroupIds<'_>,
) -> (HashMap<(usize, usize), String>, Vec<told::Cut>) {
    let link = |group: usize| {
        let link = view.groups[group].link_id.as_deref();
        link.filter(|link| !link.is_empty())
    };
    let pairs: Vec<HashMap<usize, usize>> = copies
        .iter()
        .map(|copy| counterparts(view, prefab, copy.group, &copy.frame))
        .collect();
    let mut stands: HashMap<usize, usize> = HashMap::new();
    for pairs in &pairs {
        stands.extend(pairs.iter().map(|(&own, &held)| (held, own)));
    }
    let inside = |group: usize| {
        let mut around = view.enclosing_groups(ObjectId::Group(group));
        around.any(|around| copies.iter().any(|copy| copy.group == around))
    };
    let mut cuts: Vec<told::Cut> = Vec::new();
    // One the update drops holds nothing afterwards.
    let mut stays = |id: &str, own: usize| {
        let holders = (0..view.groups.len()).filter(|&group| link(group) == Some(id));
        let other = |&group: &usize| match stands.get(&group) {
            Some(&held) => held != own,
            None => !inside(group),
        };
        let others: Vec<usize> = holders.clone().filter(other).collect();
        if others.is_empty() {
            return true;
        }
        if !cuts.iter().any(|cut| cut.link == id) {
            let node = |group: usize| view.document.entities[view.groups[group].source].id;
            cuts.push(told::Cut {
                link: id.to_string(),
                inside: holders.filter(|&held| inside(held)).map(node).collect(),
                outside: others.into_iter().any(|group| !inside(group)),
            });
        }
        false
    };
    let mut links = HashMap::new();
    for own in 0..prefab.groups.len() {
        for copy in copies {
            if links.contains_key(&(copy.on, own)) {
                continue;
            }
            let on_link = copies.iter().zip(&pairs);
            let on_link = on_link.filter(|(other, _)| other.on == copy.on);
            let mut held = on_link.filter_map(|(_, pairs)| link(*pairs.get(&own)?));
            let kept = held.find(|id| stays(id, own)).map(str::to_string);
            links.insert((copy.on, own), kept.unwrap_or_else(|| ids.link()));
        }
    }
    (links, cuts)
}

impl Job<'_> {
    /// What each copy is called once written.
    fn name(&self) -> String {
        let prefab = &self.unit.link.prefab;
        format!("prefab:{prefab}@{}", self.source.version)
    }
}
