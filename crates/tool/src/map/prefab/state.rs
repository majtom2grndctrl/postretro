//! The state of each instance of a map: what it holds beside what its prefab
//! holds now, and beside the version its name gives.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::content::{Content, Misplaced, Reads};
use super::contents::Contents;
use super::digest::{Version, is_past_telling, matches_version, version};
use super::facing::Aims;
use super::fit::Fit;
use super::keeps::Keeps;
use super::library::{Library, Unusable};
use super::name::{InstanceName, Stamp};
use super::places::Boxes;
use super::refused::refused;
use super::same::{adoptable, built_alike, holds_slid, holds_unfound, same, textures};
use crate::map::dialect::Dialect;
use crate::map::document::Document;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::merge_brushes::linked::{Motion, is_square};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::{Bounds, View};

/// What an instance is, in the order a link takes them: a link is what its
/// worst copy is, since TrenchBroom carries an edit to every copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum State {
    NoUsablePrefab,
    /// It holds what the prefab holds now.
    Current,
    /// It holds what the version in its name held; or a project's own hand
    /// made it, and nothing but labels, marks and values the prefab protects
    /// sets it apart from what the prefab holds now.
    Outdated,
    Edited,
}

impl State {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::NoUsablePrefab => "no usable prefab",
            Self::Current => "current",
            Self::Outdated => "outdated",
            Self::Edited => "edited",
        }
    }
}

/// What makes a copy edited. The last three hold back its link whatever a
/// caller asks for: nothing says where a rebuild would stand, or as what.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Edit {
    /// It holds something else. `off_axes` where that may be rounding alone:
    /// a Standard map loses some alignments off the quarter turns. `no_file`
    /// where a texture in it has none, whose size is then not known. `look`
    /// gives the textures the prefab lacks, of one a project's own hand made:
    /// it may keep several looks under one name.
    Content {
        off_axes: bool,
        no_file: bool,
        look: Vec<String>,
    },
    /// Its name, given here, names no prefab.
    Renamed(String),
    /// Its name names another prefab than its link's, given here.
    OtherPrefab(String),
    /// The author scaled or sheared it.
    Scaled,
    /// Its `_tb_transformation` does not say where it stands, or it has none
    /// and does not stand at the map's origin. Where it stands by what it
    /// holds, if that tells.
    PlaceLost(Option<Motion>),
}

/// One group of an instance's link.
#[derive(Debug, Clone)]
pub(crate) struct Copy {
    pub(crate) group: usize,
    pub(crate) state: State,
    /// Why it is edited, when it is.
    pub(crate) edit: Option<Edit>,
    /// What its name gives for a version; `None` for a name of no prefab.
    pub(crate) stamp: Option<Stamp>,
}

/// An instance alone, or every copy on its link.
#[derive(Debug, Clone)]
pub(crate) struct InstanceLink {
    /// The prefab most copies name, the first of them where even.
    pub(crate) prefab: String,
    pub(crate) state: State,
    /// File order.
    pub(crate) copies: Vec<Copy>,
    /// The prefab's version now, or why it has no use.
    pub(crate) present: Result<Version, Unusable>,
}

/// Whether any group of the map is named as a prefab's instance.
pub(crate) fn holds_instance(view: &View<'_>) -> bool {
    let mut groups = view.groups.iter();
    groups.any(|group| InstanceName::read(&group.name).is_some())
}

/// The groups of the map that are instances, or on a link with one.
pub(crate) fn instances(view: &View<'_>) -> BTreeSet<usize> {
    found(view)
        .into_iter()
        .flat_map(|link| link.groups)
        .collect()
}

/// Every link of the map at `file` that holds an instance, in file order.
/// Nothing is read from disk where there is none.
pub(crate) fn instance_links(
    index: &Index<'_>,
    file: &Path,
    definitions: &Definitions,
) -> Vec<InstanceLink> {
    instance_links_with(index, file, definitions, &|_| true)
}

/// [`instance_links`], those with a copy `wanted` takes alone.
pub(crate) fn instance_links_with(
    index: &Index<'_>,
    file: &Path,
    definitions: &Definitions,
    wanted: &dyn Fn(usize) -> bool,
) -> Vec<InstanceLink> {
    let mut found = found(&index.view);
    found.retain(|link| link.groups.iter().any(|&group| wanted(group)));
    if found.is_empty() {
        return Vec::new();
    }
    reading(file, definitions, |reads| {
        judged(&index.view, found, &Library::of_map(file), reads)
    })
}

/// `ask`, with the sizes of the textures of the map at `file`, listed on
/// first use.
fn reading<T>(file: &Path, definitions: &Definitions, ask: impl FnOnce(&Reads<'_>) -> T) -> T {
    let sizes = OnceCell::new();
    let wraps = |texture: &str| {
        let sizes = sizes.get_or_init(|| TextureSizes::for_map(file));
        sizes.wraps(texture)
    };
    ask(&Reads {
        definitions,
        wraps: &wraps,
    })
}

/// Whether an edit of the map at `file` changed what an instance holds.
pub(crate) struct Changes<'m> {
    file: &'m Path,
    definitions: &'m Definitions,
}

impl<'m> Changes<'m> {
    pub(crate) fn new(file: &'m Path, definitions: &'m Definitions) -> Self {
        Self { file, definitions }
    }

    /// Whether the group that was `earlier` holds other content as `group`,
    /// wherever either stands. One whose place does not read may.
    pub(crate) fn differ(
        &self,
        before: &View<'_>,
        earlier: usize,
        after: &View<'_>,
        group: usize,
    ) -> bool {
        let then = Content::of_instance(before, earlier);
        let now = Content::of_instance(after, group);
        let (Ok(then), Ok(mut now)) = (then, now) else {
            return true;
        };
        reading(self.file, self.definitions, |reads| {
            if holds_slid(&then, reads) != holds_slid(&now, reads) {
                return true;
            }
            // From where it stood, not from the prefab's frame.
            now.frame = now.frame.after(&then.frame.inverse()).tidy();
            !same(&then, &now, reads)
        })
    }
}

/// A link's copies and the prefab they are judged by.
pub(super) struct Found {
    pub(super) prefab: String,
    pub(super) groups: Vec<usize>,
}

pub(super) fn found(view: &View<'_>) -> Vec<Found> {
    let names: Vec<_> = view
        .groups
        .iter()
        .map(|group| InstanceName::read(&group.name).map(|name| name.prefab))
        .collect();
    let mut links: BTreeMap<&str, usize> = BTreeMap::new();
    let mut sets: Vec<Vec<usize>> = Vec::new();
    for (at, group) in view.groups.iter().enumerate() {
        let set = match group.link_id.as_deref() {
            Some(link) => *links.entry(link).or_insert(sets.len()),
            None => sets.len(),
        };
        if set == sets.len() {
            sets.push(Vec::new());
        }
        sets[set].push(at);
    }
    sets.into_iter()
        .filter_map(|groups| {
            let named: Vec<&String> = groups.iter().filter_map(|&at| names[at].as_ref()).collect();
            let times = |name: &String| named.iter().filter(|other| **other == name).count();
            let most = named.iter().map(|name| times(name)).max()?;
            let prefab = named.iter().find(|name| times(name) == most)?.to_string();
            Some(Found { prefab, groups })
        })
        .collect()
}

fn judged(
    view: &View<'_>,
    found: Vec<Found>,
    library: &Library,
    reads: &Reads<'_>,
) -> Vec<InstanceLink> {
    let mut prefabs: BTreeMap<String, Result<Document, Unusable>> = BTreeMap::new();
    for link in &found {
        let read = || usable(library, &link.prefab, view.document);
        prefabs.entry(link.prefab.clone()).or_insert_with(read);
    }
    let compared: BTreeMap<&str, Result<Compared<'_>, Unusable>> = prefabs
        .iter()
        .map(|(name, prefab)| {
            let compared = prefab
                .as_ref()
                .map(|document| Compared::of(document, reads))
                .map_err(Clone::clone);
            (name.as_str(), compared)
        })
        .collect();
    found
        .into_iter()
        .map(|link| {
            let prefab = compared[link.prefab.as_str()].as_ref();
            let copies: Vec<Copy> = link
                .groups
                .iter()
                .map(|&group| {
                    let name = InstanceName::read(&view.groups[group].name);
                    let stamp = name.as_ref().map(|name| name.stamp);
                    let (state, edit) = match prefab {
                        Err(_) => (State::NoUsablePrefab, None),
                        Ok(prefab) => prefab.judge(view, group, name, &link.prefab, reads),
                    };
                    Copy {
                        group,
                        state,
                        edit,
                        stamp,
                    }
                })
                .collect();
            InstanceLink {
                state: copies
                    .iter()
                    .map(|copy| copy.state)
                    .max()
                    .unwrap_or(State::NoUsablePrefab),
                copies,
                present: prefab.map(|prefab| prefab.version).map_err(Clone::clone),
                prefab: link.prefab,
            }
        })
        .collect()
}

/// A prefab as saved, for a map its instances can stand in.
pub(crate) struct Source {
    pub(crate) document: Document,
    pub(crate) version: Version,
}

impl Source {
    /// The prefab for the map `map`, of the file `file`.
    pub(crate) fn read(
        library: &Library,
        prefab: &str,
        map: &Document,
        file: &Path,
        definitions: &Definitions,
    ) -> Result<Self, Unusable> {
        let document = usable(library, prefab, map)?;
        Ok(Self::of(document, file, definitions))
    }

    /// The prefab `document` holds, for the map at `file`.
    pub(crate) fn of(document: Document, file: &Path, definitions: &Definitions) -> Self {
        let content = Content::of_prefab(&View::of(&document));
        let version = reading(file, definitions, |reads| version(&content, reads));
        Self { document, version }
    }

    /// What an instance of this, the prefab `prefab`, is named.
    pub(crate) fn instance_name(&self, prefab: &str) -> String {
        format!("prefab:{prefab}@{}", self.version)
    }

    /// What each of `groups` of `view`, of the map at `file`, lacks of how a
    /// rebuild leaves an instance: holding what this does, and its version
    /// too. One that only holds the same, its faces stated by other corners,
    /// would read as edited once the prefab changes.
    pub(crate) fn as_rebuilt(
        &self,
        view: &View<'_>,
        groups: &[usize],
        file: &Path,
        definitions: &Definitions,
    ) -> Vec<Fit> {
        let prefab = View::of(&self.document);
        let content = Content::of_prefab(&prefab);
        reading(file, definitions, |reads| {
            let aims = Aims::of(&content, reads);
            let rebuilt = |&group: &usize| {
                let Ok(instance) = Content::of_instance(view, group) else {
                    return Fit::default();
                };
                Fit {
                    sound: same(&content, &instance, reads)
                        && matches_version(&instance, self.version, &aims, reads),
                    past_telling: is_past_telling(&instance, &aims, reads),
                    rounded: aims.rounded(&instance, reads),
                }
            };
            groups.iter().map(rebuilt).collect()
        })
    }
}

impl Source {
    /// The groups of each link of instances of `prefab` in `view`, of the map
    /// at `file`, that would read as edited beside this and that a rebuild may
    /// write.
    pub(crate) fn edited(
        &self,
        view: &View<'_>,
        prefab: &str,
        file: &Path,
        definitions: &Definitions,
    ) -> Vec<Vec<usize>> {
        let links = found(view).into_iter();
        let links = links.filter(|link| link.prefab == prefab);
        reading(file, definitions, |reads| {
            let compared = Compared::of(&self.document, reads);
            let edited = |groups: &Vec<usize>| {
                let edits = groups.iter().filter_map(|&group| {
                    let name = InstanceName::read(&view.groups[group].name);
                    compared.judge(view, group, name, prefab, reads).1
                });
                let edits: Vec<Edit> = edits.collect();
                !edits.is_empty() && !edits.iter().any(Edit::holds_back)
            };
            links.map(|link| link.groups).filter(edited).collect()
        })
    }

    /// Whether group `group` of `view`, of the map at `file`, comes from the
    /// prefab as it is now, edited since or not: its name says so, or it
    /// holds what the prefab does.
    pub(crate) fn made(
        &self,
        view: &View<'_>,
        group: usize,
        file: &Path,
        definitions: &Definitions,
    ) -> bool {
        let name = InstanceName::read(&view.groups[group].name);
        if name.and_then(|name| name.version()) == Some(self.version) {
            return true;
        }
        let prefab = View::of(&self.document);
        let instance = Content::of_instance(view, group);
        instance.is_ok_and(|instance| {
            reading(file, definitions, |reads| {
                same(&Content::of_prefab(&prefab), &instance, reads)
            })
        })
    }
}

/// The prefab as saved, where the instances of `map` can be held against it.
fn usable(library: &Library, prefab: &str, map: &Document) -> Result<Document, Unusable> {
    let document = library.read(prefab, map.newline)?;
    // A map whose format cannot be told holds no face, so no instance is.
    if let (Ok(theirs), Ok(ours)) = (Dialect::of(&document), Dialect::of(map))
        && theirs != ours
    {
        return Err(Unusable::OtherFormat {
            prefab: theirs,
            map: ours,
        });
    }
    let refused = refused(&Index::build(&document), &library.shown(prefab));
    match refused.into_iter().next() {
        Some(refused) => Err(Unusable::Refused(refused.message)),
        None => Ok(document),
    }
}

/// A prefab ready to be held against its instances.
struct Compared<'d> {
    content: Content<'d>,
    aims: Aims,
    version: Version,
    bounds: Option<Bounds>,
    boxes: Boxes,
    dialect: Option<Dialect>,
}

impl<'d> Compared<'d> {
    fn of(document: &'d Document, reads: &Reads<'_>) -> Self {
        let view = View::of(document);
        let content = Content::of_prefab(&view);
        Self {
            version: version(&content, reads),
            aims: Aims::of(&content, reads),
            content,
            bounds: super::bounds(&view),
            boxes: Boxes::of(&Contents {
                view: &view,
                group: None,
            }),
            dialect: Dialect::of(document).ok(),
        }
    }

    /// The state of `group`, on a link of instances of `prefab`.
    fn judge(
        &self,
        view: &View<'_>,
        group: usize,
        name: Option<InstanceName>,
        prefab: &str,
        reads: &Reads<'_>,
    ) -> (State, Option<Edit>) {
        let edited = |edit| (State::Edited, Some(edit));
        let instance = match Content::of_instance(view, group) {
            Ok(instance) => instance,
            Err(Misplaced::Scaled) => return edited(Edit::Scaled),
            Err(Misplaced::Unread) => return edited(Edit::PlaceLost(None)),
        };
        let holds = same(&self.content, &instance, reads);
        let held = |version| matches_version(&instance, version, &self.aims, reads);
        let stamp = name.as_ref().map(|name| name.stamp);
        let by_project = Keeps::of(view, group) == Keeps::Every;
        let known = holds
            || stamp.and_then(Stamp::version).is_some_and(held)
            || by_project && adoptable(&self.content, &instance, reads);
        if !known {
            let marker = &view.document.entities[view.groups[group].source];
            let unplaced = by_project && marker.property("_tb_transformation").is_none();
            let lost = self.is_lost(&instance, view.groups[group].bounds);
            let places = match lost || unplaced {
                true => self.elsewhere(view, group, &instance, reads),
                false => Vec::new(),
            };
            if lost || !places.is_empty() {
                // Of several its turn is not told, nor then its pivot.
                let one = <[Motion; 1]>::try_from(places).ok();
                return edited(Edit::PlaceLost(one.map(|[place]| place)));
            }
        }
        match name {
            None => edited(Edit::Renamed(view.groups[group].name.clone())),
            Some(name) if name.prefab != prefab => edited(Edit::OtherPrefab(name.prefab)),
            Some(_) if holds => (State::Current, None),
            Some(_) if known => (State::Outdated, None),
            Some(_) => edited(Edit::Content {
                off_axes: self.dialect == Some(Dialect::Standard)
                    && !is_square(&instance.frame.rotation),
                no_file: holds_unfound(&instance, reads),
                look: match by_project {
                    true => {
                        let own = textures(&self.content);
                        let held = textures(&instance).into_iter();
                        let lacks = held.filter(|texture| !own.contains(texture));
                        lacks.map(str::to_string).collect()
                    }
                    false => Vec::new(),
                },
            }),
        }
    }

    /// The places `instance`, the group `group`, may stand at by what it
    /// holds: the one where that is the prefab's, or is but for its keys, else
    /// each where only the boxes fit. None where it is the place it has.
    fn elsewhere(
        &self,
        view: &View<'_>,
        group: usize,
        instance: &Content<'_>,
        reads: &Reads<'_>,
    ) -> Vec<Motion> {
        let contents = Contents {
            view,
            group: Some(group),
        };
        let places = self.boxes.onto(&Boxes::of(&contents));
        let stays = |place: &Motion| {
            let own = &instance.frame;
            place.rotation.abs_diff_eq(own.rotation, STILL)
                && place.translation.abs_diff_eq(own.translation, STILL)
        };
        let told = |alike: fn(&Content<'_>, &Content<'_>, &Reads<'_>) -> bool| {
            places.iter().copied().find(|place| {
                let moved = Content::of_instance(view, group).map(|held| Content {
                    frame: *place,
                    ..held
                });
                moved.is_ok_and(|moved| alike(&self.content, &moved, reads))
            })
        };
        if let Some(place) = told(adoptable) {
            return vec![place];
        }
        let there = match told(built_alike) {
            Some(place) => vec![place],
            None => places.clone(),
        };
        match !self.boxes.tell() || there.iter().any(stays) {
            true => Vec::new(),
            false => there,
        }
    }

    /// Whether what `instance` holds, within `held`, stands nowhere near
    /// where its frame puts the prefab. TrenchBroom puts every frame of a set
    /// it unlinks back to the map's origin.
    fn is_lost(&self, instance: &Content<'_>, held: Option<Bounds>) -> bool {
        let (Some(own), Some(held)) = (self.bounds, held) else {
            return false;
        };
        let corners = [own.min.x, own.max.x].into_iter().flat_map(|x| {
            [own.min.y, own.max.y]
                .into_iter()
                .flat_map(move |y| [own.min.z, own.max.z].map(|z| glam::DVec3::new(x, y, z)))
        });
        let Some(due) = Bounds::of_points(corners.map(|corner| instance.frame.point(corner)))
        else {
            return false;
        };
        let near = (due.max - due.min).max_element().max(NEAR);
        let apart = (held.min - due.max).max(due.min - held.max);
        apart.max_element() > near
    }
}

/// How far, at least, an edit may put all of an instance from its place and
/// still be an edit: two of the 64-unit tiles levels are laid out in.
const NEAR: f64 = 128.0;

/// How far off a place may be and still be the same: what TrenchBroom's six
/// digits lose.
const STILL: f64 = 1e-3;
