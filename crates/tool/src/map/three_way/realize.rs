//! The result of a merge, written as an edit of `ours`: what the merge leaves
//! alone keeps its bytes, and what it takes from `theirs` keeps those it has
//! there wherever nothing carries it elsewhere.
//!
//! See: context/lib/build_pipeline.md §Merge

mod keys;
mod places;

use std::collections::{HashMap, HashSet};

use super::carry::Carrier;
use super::motion::{STILL, alike};
use super::plan::Plan;
use super::subject::{Subjects, Who};
use crate::map::document::{Brush, NodeId};
use crate::map::edit::ids::Ids;
use crate::map::edit::{Finished, Transaction};
use crate::map::merge_brushes::linked::Motion;
use crate::map::view::ObjectId;

/// A merged map, and where each object stands in it.
pub(super) struct Realized {
    pub(super) finished: Finished,
    /// Per subject, its node in the result.
    pub(super) nodes: Vec<Option<NodeId>>,
}

/// Why an object cannot stand where the merge puts it.
pub(super) struct Unwritable {
    pub(super) subject: usize,
    pub(super) reason: String,
}

pub(super) fn realize(
    subjects: &Subjects<'_>,
    plan: &Plan,
    carrier: &Carrier<'_>,
    words: &str,
) -> Result<Result<Realized, Vec<Unwritable>>, String> {
    let ours = subjects.side(Who::Ours).file.view.document;
    let count = subjects.all.len();
    let mut writer = Writer {
        subjects,
        plan,
        carrier,
        run: Transaction::new(ours),
        ids: Ids::of(ours, ours, words.to_string()),
        stands: vec![None; count],
        nodes: (0..count).map(|at| node_in_ours(subjects, at)).collect(),
        taken_links: HashMap::new(),
        kept_ids: HashSet::new(),
        waiting_layers: HashSet::new(),
        unwritable: Vec::new(),
    };
    for subject in 0..count {
        writer.stand(subject);
    }
    writer.write_held()?;
    writer.add_entities()?;
    writer.add_brushes()?;
    writer.place_held()?;
    writer.remove()?;
    if !writer.unwritable.is_empty() {
        return Ok(Err(writer.unwritable));
    }
    let Writer { run, nodes, .. } = writer;
    Ok(Ok(Realized {
        finished: run.finish()?,
        nodes,
    }))
}

fn node_in_ours(subjects: &Subjects<'_>, subject: usize) -> Option<NodeId> {
    let object = subjects.all[subject].of(Who::Ours)?;
    subjects.side(Who::Ours).file.view.node_of(object)
}

struct Writer<'s, 'i> {
    subjects: &'s Subjects<'i>,
    plan: &'s Plan,
    carrier: &'s Carrier<'s>,
    run: Transaction<'i>,
    ids: Ids<'i>,
    /// Per container, the motion from the base's frame to where it stands in
    /// the result.
    stands: Vec<Option<Motion>>,
    nodes: Vec<Option<NodeId>>,
    /// The id the result gives each link taken from `theirs`.
    taken_links: HashMap<usize, String>,
    /// What `theirs` added under a `_tb_id` the result leaves it.
    kept_ids: HashSet<usize>,
    /// Layers added whose place in TrenchBroom's list is not settled yet.
    waiting_layers: HashSet<NodeId>,
    unwritable: Vec<Unwritable>,
}

/// Where the text of something comes from.
#[derive(Clone, Copy)]
enum From {
    Side(Who, Motion),
    /// The base's, which both sides left alone and moved otherwise.
    Base(Motion),
}

impl Writer<'_, '_> {
    fn is_present(&self, subject: usize) -> bool {
        self.plan.takes[subject].present
    }

    fn home(&self, subject: usize) -> Option<usize> {
        self.plan.home(self.subjects, subject)
    }

    /// The motion of a container in the result.
    fn stand(&mut self, subject: usize) -> Motion {
        if let Some(motion) = self.stands[subject] {
            return motion;
        }
        let around = match self.home(subject) {
            Some(home) => self.stand(home),
            None => STILL,
        };
        let held = &self.subjects.all[subject];
        let theirs = self.plan.takes[subject].theirs.motion || held.of(Who::Ours).is_none();
        let who = if theirs { Who::Theirs } else { Who::Ours };
        let motion = match held.of(who) {
            Some(object) if held.is_container() => {
                let own = self.subjects.motion(who, subject).unwrap_or(STILL);
                if own.is_still() {
                    around
                } else if around == self.subjects.around(who, subject) {
                    self.subjects.side(who).moved(object)
                } else {
                    around.after(&own).tidy()
                }
            }
            _ => around,
        };
        self.stands[subject] = Some(motion);
        motion
    }

    /// What carries `subject`, as `who`'s file holds it, to where the result
    /// has it.
    fn carry(&self, who: Who, subject: usize) -> Motion {
        let from = match self.subjects.all[subject].of(who) {
            Some(object @ (ObjectId::Group(_) | ObjectId::Entity(_))) => {
                self.subjects.side(who).moved(object)
            }
            _ => self.subjects.around(who, subject),
        };
        between(&from, &self.target(subject))
    }

    fn target(&self, subject: usize) -> Motion {
        self.stands[subject].unwrap_or(STILL)
    }

    /// Where the text of what the sides hold alike comes from: the side that
    /// has it where it stands, so that which side is `ours` tells nothing.
    fn alike(&self, subject: usize) -> From {
        let held = &self.subjects.all[subject];
        let there = Who::BOTH.into_iter().filter(|&who| held.of(who).is_some());
        let carried: Vec<(Who, Motion)> =
            there.map(|who| (who, self.carry(who, subject))).collect();
        if let Some(&(who, motion)) = carried.iter().find(|(_, motion)| motion.is_still()) {
            return From::Side(who, motion);
        }
        let (who, motion) = carried[0];
        let unchanged = held.base().is_some() && !self.plan.changed(who, subject);
        match unchanged {
            true => From::Base(self.target(subject)),
            false => From::Side(who, motion),
        }
    }

    fn side(&self, who: Who, subject: usize) -> From {
        From::Side(who, self.carry(who, subject))
    }

    /// The brush `subject` is in the result.
    fn brush(&mut self, subject: usize) -> Option<(Brush, bool)> {
        let bodies = Who::BOTH.map(|who| self.subjects.body(Some(who), subject));
        let from = match bodies {
            [Some(ours), Some(theirs)] if ours != theirs => {
                let theirs = self.plan.takes[subject].theirs.body;
                self.side(if theirs { Who::Theirs } else { Who::Ours }, subject)
            }
            _ => self.alike(subject),
        };
        let held = &self.subjects.all[subject];
        let (index, object, motion) = match from {
            From::Side(who, motion) => (self.subjects.side(who).file, held.of(who)?, motion),
            From::Base(motion) => (self.subjects.base.index, held.base()?, motion),
        };
        let ObjectId::Brush(brush) = object else {
            return None;
        };
        let (entity, at) = index.view.brushes[brush].source;
        let as_ours = matches!(from, From::Side(Who::Ours, motion) if motion.is_still());
        let brush = &index.view.document.entities[entity].brushes[at];
        let brush = self.carrier.brush(brush, &motion);
        Some((self.written(subject, brush)?, as_ours))
    }

    fn written<T>(&mut self, subject: usize, result: Result<T, String>) -> Option<T> {
        match result {
            Ok(written) => Some(written),
            Err(reason) => {
                self.unwritable.push(Unwritable { subject, reason });
                None
            }
        }
    }
}

/// The motion from `from` to `to`, none where a map would write the same.
fn between(from: &Motion, to: &Motion) -> Motion {
    if alike(from, to) {
        return STILL;
    }
    to.after(&from.inverse()).tidy()
}
