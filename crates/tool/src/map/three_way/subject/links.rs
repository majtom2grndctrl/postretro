//! Which link of a side is which of the base.
//!
//! See: context/lib/build_pipeline.md §Merge

use crate::map::three_way::pair::best;
use crate::map::view::ObjectId;
use std::collections::{HashMap, HashSet};

use super::{Subject, Subjects};

impl<'i> Subjects<'i> {
    /// The link id of a group in map `which`.
    fn link_id(&self, which: usize, subject: &Subject) -> Option<&'i str> {
        let ObjectId::Group(group) = subject.at[which]? else {
            return None;
        };
        self.map(which).view.groups[group].link_id.as_deref()
    }

    /// The name by which the files select the copies `subject` is one of.
    pub(in crate::map::three_way) fn link_name(&self, subject: usize) -> Option<&'i str> {
        (0..3).find_map(|which| self.link_id(which, &self.all[subject]))
    }

    /// Give each link one number in every map. A link's id is its name only,
    /// so the groups on it say which is which.
    pub(super) fn name_links(&mut self) {
        let mut links: [HashMap<String, usize>; 3] = Default::default();
        let mut next = 0;
        for which in 0..3 {
            for from in 0..which {
                let taken: HashSet<usize> = links[which].values().copied().collect();
                let mut votes: HashMap<(&str, &str), usize> = HashMap::new();
                for subject in &self.all {
                    if let (Some(a), Some(b)) =
                        (self.link_id(from, subject), self.link_id(which, subject))
                        && !links[which].contains_key(b)
                        && !taken.contains(&links[from][a])
                    {
                        *votes.entry((a, b)).or_default() += 2;
                    }
                }
                for ((a, b), votes) in &mut votes {
                    *votes += usize::from(a == b);
                }
                for (a, b) in best(votes) {
                    let number = links[from][a];
                    links[which].insert(b.to_string(), number);
                }
                // One of the base's that no group tells and that kept its id
                // is the same. Two new ones are not: an id derives from the
                // map, so each side may well mint the same.
                if from > 0 {
                    continue;
                }
                let taken: HashSet<usize> = links[which].values().copied().collect();
                for subject in &self.all {
                    let Some(id) = self.link_id(which, subject) else {
                        continue;
                    };
                    let number = links[from].get(id).filter(|number| !taken.contains(number));
                    if let Some(&number) = number {
                        links[which].entry(id.to_string()).or_insert(number);
                    }
                }
            }
            let mut count: HashMap<usize, usize> = HashMap::new();
            for subject in &self.all {
                if let Some(id) = self.link_id(which, subject) {
                    let number = links[which].entry(id.to_string()).or_insert_with(|| {
                        next += 1;
                        next
                    });
                    *count.entry(*number).or_default() += 1;
                }
            }
            count.retain(|_, holders| *holders > 1);
            self.shared[which] = count.into_keys().collect();
        }
        self.links = links;
    }
}
