// Which entity a name in a map means: the closest match, going out from the
// group of the entity that states the name.
// See: context/lib/build_pipeline.md §Map groups
//
// No source-format types here, so that whatever reads a map can build the tree
// from its own view of it and ask the same question.

use std::collections::HashMap;

/// A group's position in its [`GroupTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupId(pub usize);

#[derive(Debug, Clone, Default)]
pub struct Group {
    /// How a diagnostic names the group.
    pub label: String,
    /// What the author called it, from [`authored_group_name`].
    pub name: Option<String>,
    /// What an editor's linked duplicates share.
    pub link_id: Option<String>,
    /// The group around this one; `None` at map level.
    pub parent: Option<GroupId>,
}

/// The name a group's author gave it. An editor's stock `Unnamed` is no name,
/// and neither is a blank. A placed prefab is called `prefab:<name>@<version>`:
/// the version changes with every edit to the prefab, so it is dropped, and a
/// name with no version reads as it stands.
pub fn authored_group_name(raw: &str) -> Option<String> {
    let name = match raw.trim().strip_prefix("prefab:") {
        Some(prefab) => prefab.rsplit_once('@').map_or(prefab, |(name, _)| name),
        None => raw,
    }
    .trim();
    (!name.is_empty() && name != "Unnamed").then(|| name.to_owned())
}

/// A map's groups, in map order. An editor's layers are not among them: a layer
/// organizes the view, and moving an entity to another one rewires nothing.
#[derive(Debug, Clone, Default)]
pub struct GroupTree {
    groups: Vec<Group>,
    /// Per group, the first group of its copy set.
    copy_set: Vec<usize>,
}

impl GroupTree {
    /// Every parent must be in `groups`. A group whose parents lead back to it
    /// is broken authoring and stands at map level.
    pub fn new(mut groups: Vec<Group>) -> Self {
        let in_a_loop: Vec<bool> = (0..groups.len())
            .map(|start| {
                let mut current = groups[start].parent;
                for _ in 0..groups.len() {
                    match current {
                        Some(GroupId(group)) if group == start => return true,
                        Some(GroupId(group)) => current = groups[group].parent,
                        None => return false,
                    }
                }
                false
            })
            .collect();
        for (group, looped) in groups.iter_mut().zip(in_a_loop) {
            if looped {
                group.parent = None;
            }
        }
        let copy_set = copy_sets(&groups);
        Self { groups, copy_set }
    }

    /// The innermost group around `from` that has a copy around `to`, with that
    /// copy. A reference that crosses such a pair left its own copy for
    /// another one. A group is never a copy of one it sits in, so neither side
    /// of a pair holds the other entity.
    pub fn copies_between(
        &self,
        from: Option<GroupId>,
        to: Option<GroupId>,
    ) -> Option<(GroupId, GroupId)> {
        self.around(from).find_map(|group| {
            self.around(to)
                .find(|&other| self.are_copies(group, other))
                .map(|copy| (group, copy))
        })
    }

    /// Whether two groups are copies: they share a link id or a name, directly
    /// or through other groups, and neither sits in the other.
    pub fn are_copies(&self, a: GroupId, b: GroupId) -> bool {
        a != b
            && self.copy_set[a.0] == self.copy_set[b.0]
            && !self.is_inside(a, Some(b))
            && !self.is_inside(b, Some(a))
    }

    /// `group` and every group around it, outward.
    pub fn around(&self, group: Option<GroupId>) -> impl Iterator<Item = GroupId> + '_ {
        std::iter::successors(group, |&group| self.parent(group))
    }

    pub fn parent(&self, group: GroupId) -> Option<GroupId> {
        self.groups[group.0].parent
    }

    /// How many groups there are: their ids count up from 0.
    pub fn len(&self) -> usize {
        self.groups.len()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// What the author called a group, if anything.
    pub fn name(&self, group: GroupId) -> Option<&str> {
        self.groups[group.0].name.as_deref()
    }

    pub fn label(&self, group: GroupId) -> &str {
        &self.groups[group.0].label
    }

    /// Where an entity stands, for a diagnostic.
    pub fn describe(&self, group: Option<GroupId>) -> String {
        match group {
            Some(group) => format!("in {}", self.label(group)),
            None => "in no group".to_owned(),
        }
    }

    /// Whether `group` holds an entity whose innermost group is `entity`.
    pub fn holds(&self, group: GroupId, entity: Option<GroupId>) -> bool {
        self.around(entity).any(|around| around == group)
    }

    /// Whether `inner` sits inside `outer`, at any depth. A group does not sit
    /// inside itself, and every group sits inside the map (`None`).
    pub fn is_inside(&self, inner: GroupId, outer: Option<GroupId>) -> bool {
        let mut around = self.parent(inner);
        loop {
            match around {
                _ if around == outer => return true,
                Some(group) => around = self.parent(group),
                None => return false,
            }
        }
    }
}

/// Joins groups that share a link id or a name into sets, each named by its
/// first group. TrenchBroom's Duplicate gives the new group a fresh link id, so
/// a name is often the only sign left; a renamed linked copy has only its id.
fn copy_sets(groups: &[Group]) -> Vec<usize> {
    fn first(set: &[usize], mut group: usize) -> usize {
        while set[group] != group {
            group = set[group];
        }
        group
    }
    let mut set: Vec<usize> = (0..groups.len()).collect();
    let mut by_link: HashMap<&str, usize> = HashMap::new();
    let mut by_name: HashMap<&str, usize> = HashMap::new();
    for (index, group) in groups.iter().enumerate() {
        let shared = [
            group.link_id.as_deref().map(|id| (&mut by_link, id)),
            group.name.as_deref().map(|name| (&mut by_name, name)),
        ];
        for (seen, key) in shared.into_iter().flatten() {
            let earlier = *seen.entry(key).or_insert(index);
            let (a, b) = (first(&set, earlier), first(&set, index));
            set[a.max(b)] = a.min(b);
        }
    }
    (0..groups.len()).map(|group| first(&set, group)).collect()
}

/// What a name means from where it is stated. Members are the caller's own
/// indices, in the order it added them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    Missing,
    Found(usize),
    /// Several members are equally close.
    Ambiguous(Vec<usize>),
}

/// The entities of one kind that a key can name. A lookup costs the depth of the
/// group it starts in, however many copies share the name.
#[derive(Debug, Default)]
pub struct NameTable {
    by_name: HashMap<String, HashMap<Option<GroupId>, Offered>>,
}

/// The members of one name that a level offers, each list in insertion order.
#[derive(Debug, Default)]
struct Offered {
    direct: Vec<usize>,
    /// In groups inside the level, at any depth.
    nested: Vec<usize>,
}

impl NameTable {
    /// `tree` must be the one every lookup is made with.
    pub fn insert(&mut self, tree: &GroupTree, name: &str, group: Option<GroupId>, member: usize) {
        let levels = self.by_name.entry(name.to_owned()).or_default();
        levels.entry(group).or_default().direct.push(member);
        let mut inner = group;
        while let Some(group) = inner {
            inner = tree.parent(group);
            levels.entry(inner).or_default().nested.push(member);
        }
    }

    /// The closest member called `name`, seen from an entity in `from`. Each
    /// level outward offers what sits directly in it, then what sits in groups
    /// inside it, and the first of these with a match decides. Direct members
    /// go first so that placing a group cannot disturb a reference between two
    /// entities outside it.
    pub fn closest(&self, tree: &GroupTree, from: Option<GroupId>, name: &str) -> Lookup {
        let Some(levels) = self.by_name.get(name) else {
            return Lookup::Missing;
        };
        let mut level = from;
        loop {
            if let Some(offered) = levels.get(&level) {
                for members in [&offered.direct, &offered.nested] {
                    match members.as_slice() {
                        [] => {}
                        [only] => return Lookup::Found(*only),
                        _ => return Lookup::Ambiguous(members.clone()),
                    }
                }
            }
            match level {
                Some(group) => level = tree.parent(group),
                None => return Lookup::Missing,
            }
        }
    }
}

#[cfg(test)]
mod tests;
