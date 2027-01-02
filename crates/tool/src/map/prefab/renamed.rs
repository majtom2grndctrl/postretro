//! What the rename of a texture does to the versions in the names of
//! instances. A version says what an instance was made from. Once that takes
//! the new name too, the name has to give the version it has then, or the
//! instance reads as edited by its next change of prefab.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use super::content::{Content, Reads};
use super::digest::{Version, carried, matches_version, version};
use super::facing::Aims;
use super::library::{Library, Unusable};
use super::name::InstanceName;
use super::same::same;
use super::state::found;
use crate::map::dialect::Dialect;
use crate::map::document::Document;
use crate::map::fgd::Definitions;
use crate::map::query::diff::textures::{NOT_FOUND, TextureSizes, Wraps};
use crate::map::view::{ObjectId, View};

/// Every face named `old`, case aside, takes `new`.
pub(crate) struct Rename<'r> {
    pub(crate) old: &'r str,
    pub(crate) new: &'r str,
}

/// What a rename in one map means for its instances.
#[derive(Default)]
pub(crate) struct Followed {
    /// Each group whose name takes another version, and that name.
    pub(crate) names: Vec<(usize, String)>,
    pub(crate) behind: Vec<Behind>,
    pub(crate) unread: Vec<Unread>,
    /// The files of the prefabs the map holds instances of, where they read.
    pub(crate) prefabs: Vec<PathBuf>,
    /// Whether the new texture has no file here, so that the versions count
    /// on its having the old one's size.
    pub(crate) lends_size: bool,
}

/// Instances the rename writes in, whose prefab keeps the old name.
pub(crate) struct Behind {
    pub(crate) prefab: String,
    pub(crate) path: PathBuf,
    pub(crate) groups: Vec<usize>,
}

/// A prefab whose file is there and does not read, with instances the rename
/// writes in: once mended it may hold the old name, and the next update would
/// undo the rename.
pub(crate) struct Unread {
    pub(crate) path: PathBuf,
    pub(crate) why: String,
}

/// The map a rename runs in, as read and with its faces renamed.
pub(crate) struct Renamed<'m> {
    pub(crate) before: &'m View<'m>,
    pub(crate) after: &'m View<'m>,
    pub(crate) library: &'m Library,
    pub(crate) definitions: &'m Definitions,
    pub(crate) sizes: &'m TextureSizes,
}

impl Rename<'_> {
    /// Whether a face named `texture` is renamed; not one that has the name.
    fn takes(&self, texture: &str) -> bool {
        texture != self.new && texture.to_lowercase() == self.old.to_lowercase()
    }

    fn on(&self, document: &Document) -> Document {
        put(document, self.new, |texture| self.takes(texture))
    }

    /// What `map` has to change besides its faces. `in_run` tells whether the
    /// run renames in the prefab file at a path too.
    pub(crate) fn followed(&self, map: &Renamed<'_>, in_run: &dyn Fn(&Path) -> bool) -> Followed {
        let view = map.before;
        let mut out = Followed::default();
        // By prefab, each copy with the place of its link.
        let mut held: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
        for (link, found) in found(view).into_iter().enumerate() {
            for group in found.groups {
                let name = InstanceName::read(&view.groups[group].name);
                let prefab = name.map_or_else(|| found.prefab.clone(), |name| name.prefab);
                held.entry(prefab).or_default().push((link, group));
            }
        }
        if held.is_empty() {
            return out;
        }
        let taken = textures(view.document).filter(|(_, texture)| self.takes(texture));
        let taken: Vec<((usize, usize), &str)> = taken.collect();
        let brushes: HashSet<(usize, usize)> = taken.iter().map(|(brush, _)| *brush).collect();
        let brushes =
            (0..view.brushes.len()).filter(|&at| brushes.contains(&view.brushes[at].source));
        let reached: HashSet<usize> = brushes
            .flat_map(|brush| view.enclosing_groups(ObjectId::Brush(brush)))
            .collect();
        let spelled = taken.into_iter().map(|(_, texture)| texture);
        let spelled: BTreeSet<&str> = spelled.chain([self.old]).collect();

        let sized = |texture: &str| map.sizes.wraps(texture);
        let found = |texture: &str| sized(texture).drawn != NOT_FOUND;
        // The texture's file has one of the two names, before its own rename
        // or after it, and the size it has there is the size of both.
        let lent = |texture: &str| -> Wraps {
            let is = |name: &str| texture.to_lowercase() == name.to_lowercase();
            sized(match (is(self.old), is(self.new)) {
                (true, _) if !found(texture) => self.new,
                (_, true) if !found(texture) => self.old,
                _ => texture,
            })
        };
        let plain = Reads {
            definitions: map.definitions,
            wraps: &sized,
        };
        let now = Reads {
            wraps: &lent,
            ..plain
        };
        out.lends_size = found(self.old) && !found(self.new);
        // A name given while neither had a file goes by no size.
        let was = if found(self.old) == found(self.new) {
            vec![plain]
        } else {
            vec![plain, now]
        };

        for (prefab, copies) in held {
            let path = map.library.path(&prefab);
            let saved = map.library.read(&prefab, view.document.newline);
            let groups = copies.iter().map(|&(_, group)| group);
            let written: Vec<usize> = groups.filter(|group| reached.contains(group)).collect();
            let saved = match saved {
                Ok(saved) => Some(saved),
                Err(Unusable::Unread(why)) if !written.is_empty() => {
                    out.unread.push(Unread { path, why });
                    continue;
                }
                Err(_) => None,
            };
            let mut after = None;
            if let Some(saved) = &saved {
                if textures(saved).any(|(_, texture)| self.takes(texture)) {
                    if !in_run(&path) {
                        if !written.is_empty() {
                            out.behind.push(Behind {
                                prefab,
                                path,
                                groups: written,
                            });
                        }
                        continue;
                    }
                    after = Some(self.on(saved));
                }
                out.prefabs.push(path);
            }
            let saved = saved.filter(|saved| shares_format(saved, view.document));
            let aims = saved.as_ref().map(|saved| {
                let prefab = View::of(saved);
                Aims::of(&Content::of_prefab(&prefab), &now)
            });
            let judge = Judge {
                rename: self,
                was: &was,
                now: &now,
                spelled: &spelled,
                aims: aims.unwrap_or_default(),
                after: after.filter(|_| saved.is_some()),
                saved,
                known: OnceCell::new(),
            };
            let versions = judge.versions(map, &copies, &reached);
            out.names.extend(
                versions
                    .into_iter()
                    .map(|(group, version)| (group, format!("prefab:{prefab}@{version}"))),
            );
        }
        out.names.sort_unstable();
        out
    }
}

/// The instances of one prefab in one map, each told what its name is to give.
struct Judge<'j> {
    rename: &'j Rename<'j>,
    /// The ways to read what was before, one of which the versions were made
    /// by.
    was: &'j [Reads<'j>],
    now: &'j Reads<'j>,
    /// The facings the prefab holds, which no rename changes.
    aims: Aims,
    /// Each way the map writes the old name.
    spelled: &'j BTreeSet<&'j str>,
    /// The prefab on disk; `None` without one, or in the other format.
    saved: Option<Document>,
    /// The prefab as this run leaves it, where it renames in it.
    after: Option<Document>,
    known: OnceCell<Vec<(Version, Version)>>,
}

impl Judge<'_> {
    /// The group of each copy whose name takes another version, and which.
    /// `copies` gives each with its link; `reached` holds the groups with a
    /// face renamed in them.
    fn versions(
        &self,
        map: &Renamed<'_>,
        copies: &[(usize, usize)],
        reached: &HashSet<usize>,
    ) -> Vec<(usize, Version)> {
        let mut told: Vec<(usize, Version)> = Vec::new();
        // What a version became, by a copy on the link that held its content.
        let mut shown: BTreeMap<(usize, Version), Version> = BTreeMap::new();
        let mut edited = Vec::new();
        for &(link, group) in copies {
            let Some(name) = InstanceName::read(&map.before.groups[group].name) else {
                continue;
            };
            let read = |view| Content::of_instance(view, group).ok();
            let (before, after) = (read(map.before), read(map.after));
            if let (Some(before), Some(after)) = (before, after) {
                if !reached.contains(&group) {
                    if self.stays(&before, name.version()) {
                        continue;
                    }
                } else if let Some(version) = self.present(&before, &after, name.version()) {
                    told.push((group, version));
                    continue;
                } else if let Some(own) = name.version()
                    && let Some(version) = self.carried(&before, &after, own)
                {
                    shown.entry((link, own)).or_insert(version);
                    told.push((group, version));
                    continue;
                }
            }
            edited.extend(name.version().map(|version| (link, group, version)));
        }
        // An edited one came from what its name gives, whatever it holds.
        for (link, group, own) in edited {
            let mut known = self.known().iter();
            let known = known.find(|(was, _)| *was == own).map(|(_, is)| *is);
            let version = known.or_else(|| shown.get(&(link, own)).copied());
            told.extend(version.map(|version| (group, version)));
        }
        told.retain(|&(group, version)| {
            let name = InstanceName::read(&map.before.groups[group].name);
            name.is_none_or(|name| name.version() != Some(version))
        });
        told
    }

    /// Whether an instance with no face to rename is no edited one, so that
    /// its name says what it did.
    fn stays(&self, before: &Content<'_>, own: Option<Version>) -> bool {
        own.is_some_and(|own| {
            self.was
                .iter()
                .any(|was| matches_version(before, own, &self.aims, was))
        }) || self.is_present(before)
    }

    fn is_present(&self, before: &Content<'_>) -> bool {
        self.saved.as_ref().is_some_and(|saved| {
            let prefab = Content::of_prefab(&View::of(saved));
            self.was.iter().any(|was| same(&prefab, before, was))
        })
    }

    /// The version of an instance that holds what the prefab does before the
    /// run: the prefab's after it, but where the new texture is of another
    /// size, so that offsets a motion wrapped draw apart. Such a one is
    /// outdated then, by a version of its own. So is one that `own`, the
    /// version its name gives, was made from, whose faces other points state
    /// than the prefab's do now: by the prefab's version it would be edited.
    fn present(
        &self,
        before: &Content<'_>,
        after: &Content<'_>,
        own: Option<Version>,
    ) -> Option<Version> {
        let (saved, renamed) = (self.saved.as_ref()?, self.after.as_ref()?);
        if !self.is_present(before) {
            return None;
        }
        let renamed = Content::of_prefab(&View::of(renamed));
        if same(&renamed, after, self.now) {
            let present = version(&renamed, self.now);
            let own = own.filter(|_| !matches_version(after, present, &self.aims, self.now));
            let own = own.and_then(|own| self.carried(before, after, own));
            return Some(own.unwrap_or(present));
        }
        let prefab = Content::of_prefab(&View::of(saved));
        let own = |was| self.carried(before, after, version(&prefab, was));
        let own = self.was.iter().find_map(own);
        Some(own.unwrap_or_else(|| version(after, self.now)))
    }

    fn carried(&self, before: &Content<'_>, after: &Content<'_>, own: Version) -> Option<Version> {
        let mut was = self.was.iter();
        was.find_map(|was| carried((before, was), (after, self.now), own, &self.aims))
    }

    /// Versions the prefab is known to have had, each with the one that
    /// content has once renamed. Where the prefab was renamed in a run before
    /// this one, the old name is put back for each texture it holds: a
    /// version met that way was the prefab's, and no other change was made
    /// since. One that held the new texture already is not met.
    fn known(&self) -> &[(Version, Version)] {
        self.known.get_or_init(|| {
            let Some(saved) = &self.saved else {
                return Vec::new();
            };
            let mut known = Vec::new();
            let mut add = |before: &Document, after: &Document| {
                let read =
                    |document, reads| version(&Content::of_prefab(&View::of(document)), reads);
                let after = read(after, self.now);
                known.extend(self.was.iter().map(|was| (read(before, was), after)));
            };
            if let Some(after) = &self.after {
                add(saved, after);
                return known;
            }
            let held: BTreeSet<&str> = textures(saved).map(|(_, texture)| texture).collect();
            for texture in held {
                for &old in self.spelled {
                    let before = put(saved, old, |held| held == texture);
                    add(&before, &self.rename.on(&before));
                }
            }
            known
        })
    }
}

fn shares_format(prefab: &Document, map: &Document) -> bool {
    match (Dialect::of(prefab), Dialect::of(map)) {
        (Ok(theirs), Ok(ours)) => theirs == ours,
        // One with no face is of either.
        _ => true,
    }
}

/// Each face's texture, with the entity and the brush the face is of.
fn textures(document: &Document) -> impl Iterator<Item = ((usize, usize), &str)> {
    let brushes = document
        .entities
        .iter()
        .enumerate()
        .flat_map(|(at, entity)| {
            let brushes = entity.brushes.iter().enumerate();
            brushes.map(move |(held, brush)| ((at, held), brush))
        });
    brushes.flat_map(|(at, brush)| {
        let faces = brush.faces.iter();
        faces.map(move |face| (at, face.surface.texture.as_str()))
    })
}

/// `document` with `name` on each face whose texture `takes` does.
fn put(document: &Document, name: &str, takes: impl Fn(&str) -> bool) -> Document {
    let mut out = document.clone();
    let taken = textures(document).filter(|(_, texture)| takes(texture));
    let brushes: BTreeSet<(usize, usize)> = taken.map(|(brush, _)| brush).collect();
    for (entity, brush) in brushes {
        let faces = &mut out.entities[entity].edit().brushes[brush].edit().faces;
        for face in faces.iter_mut().filter(|face| takes(&face.surface.texture)) {
            face.set_texture(name);
        }
    }
    out
}
