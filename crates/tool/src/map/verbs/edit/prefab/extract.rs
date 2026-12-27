//! `extract`: a group written to a prefab file, its copies made instances of
//! it where they stand, or, with `--overwrite`, an edited instance saved
//! over its own prefab.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use glam::{DMat3, DVec3};

use super::super::beside::Beside;
use super::super::chain::{Chain, How};
use super::super::containers::carry::not_a_group;
use super::super::exact_args;
use super::super::group_ids::GroupIds;
use super::super::{Map, Seams, Session};
use super::contents::Ids;
use super::instance::{Keeps, fresh, links_inside};
use super::rebuild::{Rebuild, rebuild};
use super::saved::{Made, Saved};
use super::taken;
use super::twins::{Twin, cuts, ties, twins};
use crate::map::dialect::Dialect;
use crate::map::document::{Document, NodeId};
use crate::map::exact::ExactMotion;
use crate::map::index::descriptor::shell_word;
use crate::map::merge::linked::{Motion, parse_placement};
use crate::map::output::Output;
use crate::map::prefab::{
    Copy, Edit, InstanceLink, Library, Reason, Source, State, instance_links_with, instances,
    is_allowed, listed, named_in, prefab_of_file, protected_keys, refused_in, shown,
};
use crate::map::protected;
use crate::map::query::diff::content::bounds_text;
use crate::map::save;
use crate::map::verbs::args::Args;
use crate::map::verbs::new::{empty_map, game_of};
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::verbs::walk::maps_under;
use crate::map::view::containers::{LINK_KEY, TB_NAME_KEY};
use crate::map::view::{ObjectId, View};

/// Which prefab the run writes.
enum Asked {
    New { name: String, pivot: DVec3 },
    Overwrite,
}

impl Asked {
    fn read(args: &Args) -> Result<Self, Refusal> {
        let (name, pivot) = (args.value("--name"), args.value("--pivot"));
        if args.switch("--overwrite") {
            return match name.or(pivot) {
                None => Ok(Self::Overwrite),
                Some(_) => Err(usage(
                    "extract --overwrite saves an instance over its own prefab, in that prefab's \
                     frame, so it takes neither --name nor --pivot",
                )),
            };
        }
        let name = name.ok_or_else(|| {
            usage(
                "extract needs --name, which the prefab's file takes; to save an instance over \
                 its own prefab, --overwrite instead",
            )
        })?;
        let pivot = pivot.ok_or_else(|| {
            usage("extract needs --pivot x,y,z, the point of the map `place` puts at its --at")
        })?;
        let pivot = exact_args::point("extract: --pivot", pivot)?;
        let shift = ExactMotion::turning(&DMat3::IDENTITY)
            .expect("no turn")
            .shifted_by(pivot);
        Ok(Self::New {
            name: name.to_string(),
            pivot: shift.approx().translation,
        })
    }
}

pub(in crate::map::verbs::edit) fn extract(
    args: &Args,
    map: &Map<'_>,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    let asked = Asked::read(args)?;
    map.needed_by("extract")?;
    if args.positionals.is_empty() {
        return Err(usage("extract needs a group"));
    }
    let opening = map.open()?;
    let mut session = Session::new(opening, args);
    let selected = session.select(&args.positionals, false)?;
    let prefab = match selected[..] {
        [ObjectId::Group(group)] => match plan(&mut session, group, &asked) {
            Ok(prefab) => prefab,
            Err(reasons) => {
                session.problems.extend(reasons);
                None
            }
        },
        [object] => {
            not_a_group(&mut session, "extract", object);
            None
        }
        _ => return Err(usage("extract takes one group")),
    };
    let (step, read) = session.close()?;
    let (opened, opening) = map.read().expect("the verb read the map");
    let mut chain = Chain::of_one(opening, read);
    chain.take(None, step);
    chain.finish(opened, &How::of(args), seams, prefab)
}

/// What the run writes, once nothing speaks against it.
struct Plan {
    prefab: String,
    /// The prefab as read; `None` for a new one.
    over: Option<save::Opened>,
    /// The copies, the selected one first.
    twins: Vec<Twin>,
    /// Per copy, the prefab's frame onto the map.
    frames: Vec<Motion>,
    /// The keys each entity of the selected copy protects in the prefab.
    protected: HashMap<usize, Vec<String>>,
}

/// Plan the prefab and rewrite each copy of `group` in the session; `None`
/// where the prefab holds what the instance does.
fn plan(
    session: &mut Session<'_>,
    group: usize,
    asked: &Asked,
) -> Result<Option<Beside>, Vec<String>> {
    let one = |reason: String| vec![reason];
    let opening = session.opening;
    let typed = opening.input.typed.as_str();
    let file = Path::new(typed);
    let map = shell_word(typed).into_owned();
    let library = Library::of_map(file);
    let named = session.describe(ObjectId::Group(group));

    refuse_place(session, group, file, &map).map_err(|reason| one(reason.to_string()))?;
    let over = match asked {
        Asked::New { name, .. } => {
            refuse_name(&library, name).map_err(one)?;
            None
        }
        Asked::Overwrite => match overwritten(session, group, file, &map, &library).map_err(one)? {
            Some(link) => Some(link),
            None => return Ok(None),
        },
    };
    refuse_turned(session, group, &map).map_err(|reason| one(reason.to_string()))?;

    let twins = twins(session, group).map_err(one)?;
    refuse_names(session, group, &twins, asked, &map).map_err(|reason| one(reason.to_string()))?;
    refuse_nested(session, group).map_err(one)?;
    if !instances(&session.index.view).contains(&group) {
        refuse_reach(session, &twins, &named, &map)?;
    }
    // A key one copy protects may stand on an entity another copy names.
    for twin in &twins {
        let refused = refused_in(&session.index, typed, twin.group);
        if !refused.is_empty() {
            return Err(refused.into_iter().map(|held| held.message).collect());
        }
    }
    for twin in &twins {
        session.lock(ObjectId::Group(twin.group));
    }
    if !session.problems.is_empty() {
        return Ok(None);
    }

    let (prefab, frames) = match (asked, &over) {
        (Asked::New { name, pivot }, _) => {
            let frame = Motion::shift(*pivot);
            let frames = twins.iter().map(|twin| twin.motion.after(&frame).tidy());
            (name.clone(), frames.collect())
        }
        (Asked::Overwrite, Some(link)) => {
            let frames = twins
                .iter()
                .map(|twin| standing(&session.index.view, twin.group));
            let frames: Option<Vec<Motion>> = frames.collect();
            let lost = || one(format!("{named} has a copy whose place does not read"));
            (link.prefab.clone(), frames.ok_or_else(lost)?)
        }
        (Asked::Overwrite, None) => unreachable!("an instance has a link"),
    };
    let opened = over
        .as_ref()
        .map(|link| save::open(&library.path(&link.prefab)))
        .transpose()
        .map_err(one)?;
    let plan = Plan {
        prefab,
        over: opened,
        protected: protected_in(session, &twins),
        twins,
        frames,
    };
    plan.written(session, file, &library).map(Some).map_err(one)
}

/// Refuse a group whose instances no verb could save or place: one in a
/// prefab's own file, or inside an instance.
fn refuse_place(session: &Session<'_>, group: usize, file: &Path, map: &str) -> Result<(), Reason> {
    let named = |group| {
        let descriptor = session.index.shell_descriptor(ObjectId::Group(group));
        descriptor.into_owned()
    };
    if let Some(prefab) = prefab_of_file(file) {
        return Err(Reason::FromPrefabFile {
            group: named(group),
            prefab,
            map: map.to_string(),
        });
    }
    let view = &session.index.view;
    let instances = instances(view);
    let around: Vec<usize> = view.enclosing_groups(ObjectId::Group(group)).collect();
    let Some(&instance) = around.iter().find(|around| instances.contains(around)) else {
        return Ok(());
    };
    let linked = |around: &&usize| **around == instance || session.links.is_instance(**around);
    let outer = around.iter().rev().find(linked).unwrap_or(&instance);
    Err(Reason::InsideInstance {
        group: named(group),
        instance: named(instance),
        map: map.to_string(),
        outer: named(*outer),
    })
}

/// Refuse a name no new prefab may take.
fn refuse_name(library: &Library, name: &str) -> Result<(), String> {
    if !is_allowed(name) {
        let name = name.to_string();
        return Err(Reason::BadName { name }.to_string());
    }
    let path = library.path(name);
    let file = shell_word(&library.shown(name)).into_owned();
    // A link that leads nowhere takes the name too.
    if std::fs::symlink_metadata(&path).is_ok() {
        let prefab = name.to_string();
        return Err(Reason::NameTaken { prefab, path: file }.to_string());
    }
    let maps = maps_under(library.mod_root())?;
    let held = maps.iter().filter(|map| {
        let bytes = std::fs::read(map).unwrap_or_default();
        named_in(&String::from_utf8_lossy(&bytes))
            .iter()
            .any(|held| held == name)
    });
    let held: Vec<String> = held.map(|map| shown(map)).collect();
    if held.is_empty() {
        return Ok(());
    }
    Err(Reason::NameHeld {
        prefab: name.to_string(),
        path: file,
        maps: held.join(" and "),
    }
    .to_string())
}

/// The link `--overwrite` saves; `None`, said so, where there is nothing to
/// save.
fn overwritten(
    session: &mut Session<'_>,
    group: usize,
    file: &Path,
    map: &str,
    library: &Library,
) -> Result<Option<InstanceLink>, String> {
    let definitions = &session.opening.definitions;
    let links = instance_links_with(&session.index, file, definitions, &|held| held == group);
    let shell = |group| {
        let descriptor = session.index.shell_descriptor(ObjectId::Group(group));
        descriptor.into_owned()
    };
    let named = shell(group);
    let Some(link) = links.into_iter().next() else {
        let map = map.to_string();
        return Err(Reason::NoInstance { group: named, map }.to_string());
    };
    let prefab = link.prefab.clone();
    if link.state == State::Current {
        session.notes.notes.push(format!(
            "{named} holds what prefab `{prefab}` does, so there is nothing to save"
        ));
        return Ok(None);
    }
    if link.saves(group) {
        return Ok(Some(link));
    }
    let held_back = |copy: &Copy| {
        let edit = copy.edit.as_ref();
        edit.is_some_and(Edit::holds_back)
    };
    if link.state != State::Edited || link.copies.iter().any(held_back) {
        let typed = session.opening.input.typed.as_str();
        let says = link.says(&session.index, typed, library);
        return Err(says.unwrap_or_else(|| format!("{named} cannot be saved")));
    }
    // Its name gives another version than the prefab's.
    let other = link.copies.iter().find(|copy| link.saves(copy.group));
    let anew = format!("extract {map} {named} --name <new name> --pivot <x,y,z>");
    let way = match other {
        Some(other) => format!(
            "`extract {map} {} --overwrite` saves the same edit from another copy on its link, \
             whose name does",
            shell(other.group)
        ),
        None => format!("`{anew}` keeps the edit as a prefab of its own"),
    };
    Err(Reason::ChangedSince {
        group: named,
        prefab,
        way,
    }
    .to_string())
}

/// The prefab's frame onto the map, for an instance whose place reads.
fn standing(view: &View<'_>, group: usize) -> Option<Motion> {
    let entity = &view.document.entities[view.groups[group].source];
    match entity.property("_tb_transformation") {
        Some(text) => Some(Motion::placed(&parse_placement(text)?)?.tidy()),
        None => Some(Motion::shift(DVec3::ZERO)),
    }
}

/// Refuse a group turned off the quarter turns, and name a copy that is not.
fn refuse_turned(session: &Session<'_>, group: usize, map: &str) -> Result<(), Reason> {
    let view = &session.index.view;
    let square = |group: usize| {
        let entity = &view.document.entities[view.groups[group].source];
        let placement = entity
            .property("_tb_transformation")
            .and_then(parse_placement);
        placement.is_none_or(|placed| {
            let axes = [placed.x_axis, placed.y_axis, placed.z_axis];
            axes.iter().all(|axis| {
                let axis = axis.truncate();
                let longest = axis.abs().max_element();
                (axis.length() - longest).abs() <= 1e-9 * longest.max(1.0)
            })
        })
    };
    if square(group) {
        return Ok(());
    }
    let named = |group| {
        let descriptor = session.index.shell_descriptor(ObjectId::Group(group));
        descriptor.into_owned()
    };
    let link = view.groups[group].link_id.as_ref();
    let other = (0..view.groups.len()).find(|&other| {
        link.is_some_and(|link| !link.is_empty())
            && view.groups[other].link_id.as_ref() == link
            && square(other)
    });
    let way = match other {
        Some(other) => format!(
            "{} is on its link and stands square, so `extract {map} {}` with the same options \
             saves the same contents",
            named(other),
            named(other)
        ),
        None => "only the author can turn it back, in TrenchBroom".to_string(),
    };
    Err(Reason::OffAxes {
        group: named(group),
        way,
    })
}

/// Refuse copies that name a group inside differently: a prefab takes one
/// name, and TrenchBroom keeps one typed in a copy to that copy.
fn refuse_names(
    session: &Session<'_>,
    group: usize,
    twins: &[Twin],
    asked: &Asked,
    map: &str,
) -> Result<(), Reason> {
    let view = &session.index.view;
    let shell = |group| {
        let descriptor = session.index.shell_descriptor(ObjectId::Group(group));
        descriptor.into_owned()
    };
    let name = |group: usize| view.groups[group].name.as_str();
    let places = 0..twins[0].groups.len();
    let differ = |&place: &usize| {
        let mut others = twins.iter().map(|twin| twin.groups[place]);
        others.any(|other| name(other) != name(twins[0].groups[place]))
    };
    let mut names: Vec<String> = Vec::new();
    for place in places.filter(differ) {
        for twin in twins {
            let named = name(twin.groups[place]);
            names.push(format!("\"{named}\" in {}", shell(twin.group)));
        }
    }
    if names.is_empty() {
        return Ok(());
    }
    let unlink = ties(session, group, twins).into_iter().map(shell);
    let form = match asked {
        Asked::New { name, .. } => format!("--name {name} --pivot <x,y,z>"),
        Asked::Overwrite => "--overwrite".to_string(),
    };
    let named = shell(group);
    Err(Reason::NamesDiffer {
        names: names.join(", "),
        unlink: format!("unlink {map} {}", unlink.collect::<Vec<_>>().join(" ")),
        extract: format!("extract {map} {named} {form}"),
        group: named,
    })
}

/// Refuse a group on a link that nests, or in a linked room on one: an edit
/// cannot reach every copy alike.
fn refuse_nested(session: &Session<'_>, group: usize) -> Result<(), String> {
    let view = &session.index.view;
    let around = view.enclosing_groups(ObjectId::Group(group));
    for held in std::iter::once(group).chain(around) {
        session.links.touch_instance(view.document, held)?;
    }
    Ok(())
}

/// Refuse a group that holds one copy of a link that reaches outside it and
/// its copies: inside an instance that one could not follow the rest.
fn refuse_reach(
    session: &Session<'_>,
    twins: &[Twin],
    named: &str,
    map: &str,
) -> Result<(), Vec<String>> {
    let shell = |group| {
        let descriptor = session.index.shell_descriptor(ObjectId::Group(group));
        descriptor.into_owned()
    };
    let cuts = cuts(&session.index.view, twins);
    let reasons: Vec<String> = cuts
        .iter()
        .filter(|cut| !cut.outside.is_empty())
        .map(|cut| {
            let inner = cut
                .places
                .iter()
                .map(|&place| shell(twins[0].groups[place]));
            let outside = cut.outside.iter().map(|&group| shell(group));
            let reason = Reason::ReachesOut {
                group: named.to_string(),
                link: cut.link.clone(),
                inner: inner.collect::<Vec<_>>().join(" "),
                outside: outside.collect::<Vec<_>>().join(" and "),
                map: map.to_string(),
            };
            reason.to_string()
        })
        .collect();
    match reasons.is_empty() {
        true => Ok(()),
        false => Err(reasons),
    }
}

/// The keys each entity of the first copy protects in the prefab, by its
/// place in the document: those that any copy's counterpart protects.
fn protected_in(session: &Session<'_>, twins: &[Twin]) -> HashMap<usize, Vec<String>> {
    let entities = &session.index.view.document.entities;
    let first = twins[0].entities.iter().enumerate();
    let keys = first.map(|(place, &entity)| {
        let mut keys = protected::keys(&entities[entity]);
        for twin in &twins[1..] {
            for key in protected_keys(&entities[twin.entities[place]]) {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        (entity, keys)
    });
    keys.filter(|(_, keys)| !keys.is_empty()).collect()
}

impl Plan {
    /// Make the prefab's file, rebuild each copy from it and report both.
    fn written(
        self,
        session: &mut Session<'_>,
        file: &Path,
        library: &Library,
    ) -> Result<Beside, String> {
        let opening = session.opening;
        let document = opening.document();
        let mut ids = GroupIds::of(session);
        let read = match &self.over {
            Some(opened) => Document::parse(opened.text.clone()).map_err(|e| e.to_string())?,
            None => {
                let blank = empty_map(&game_of(file)?, Dialect::of(document)?);
                let blank = blank.replace('\n', document.newline);
                Document::parse(blank).map_err(|e| e.to_string())?
            }
        };
        let saved = self.saved(session, &read, &mut || ids.link())?;
        let text = saved.finished.text.replace("\r\n", "\n");
        let text = text.replace('\n', document.newline);
        let prefab = Document::parse(text).map_err(|error| error.to_string())?;
        let source = Source::of(prefab, file, &opening.definitions);

        self.rebuild(session, &mut ids, &source, &saved.groups)?;
        self.say_links(session, &View::of(&read), &source);
        self.say_scripts(session, file)?;
        self.say_copies(session, file, &source);

        let shown = library.shown(&self.prefab);
        let map = shell_word(&opening.input.typed).into_owned();
        let if_map_fails = match &self.over {
            None => format!("Prefab {shown} was written: delete it before you run this again."),
            Some(_) => {
                let groups: Vec<usize> = self.twins.iter().map(|twin| twin.group).collect();
                let view = &session.index.view;
                let edited = source.edited(view, &groups, &self.prefab, file, &opening.definitions);
                format!(
                    "The edit is safe in prefab {shown}, which was written; `update-prefabs {} \
                     {map}{}` finishes this map.",
                    self.prefab,
                    if edited { " --overwrite" } else { "" }
                )
            }
        };
        Ok(Beside {
            path: library.path(&self.prefab),
            file: shown,
            opened: self.over,
            read,
            finished: saved.finished,
            version: source.version.to_string(),
            if_map_fails,
        })
    }

    fn saved(
        &self,
        session: &Session<'_>,
        read: &Document,
        link: &mut dyn FnMut() -> String,
    ) -> Result<Saved, String> {
        let document = session.opening.document();
        // Text goes from one file to the other as it is, line ends included.
        let other = (read.newline != document.newline).then(|| {
            let text = document.print().replace("\r\n", "\n");
            Document::parse(text.replace('\n', read.newline))
        });
        let other = other.transpose().map_err(|error| error.to_string())?;
        let view = View::of(other.as_ref().unwrap_or(document));
        let made = Made {
            view: &view,
            group: self.twins[0].group,
            frame: self.frames[0],
            protected: &self.protected,
            sizes: session.opening.sizes(),
            definitions: &session.opening.definitions,
        };
        made.saved(read, self.over.is_none(), link)
    }

    /// Rebuild each copy from `source`, whose groups are those of the first
    /// copy at `groups`, and make it an instance.
    fn rebuild(
        &self,
        session: &mut Session<'_>,
        ids: &mut GroupIds<'_>,
        source: &Source,
        groups: &[usize],
    ) -> Result<(), String> {
        let view = &session.index.view;
        let nodes: Vec<NodeId> = self
            .twins
            .iter()
            .map(|twin| view.document.entities[view.groups[twin.group].source].id)
            .collect();
        let place = |group: usize| {
            let first = &self.twins[0].groups;
            first.iter().position(|&held| held == groups[group])
        };
        let places: Vec<usize> = (0..groups.len()).filter_map(place).collect();
        // One link a group inside, on every copy, that nothing else holds.
        let cut = cuts(view, &self.twins);
        let mut links: BTreeMap<usize, String> = BTreeMap::new();
        for held in 0..self.twins[0].groups.len() {
            let on = |twin: &Twin| view.groups[twin.groups[held]].link_id.clone();
            let own = on(&self.twins[0]).filter(|link| !link.is_empty());
            let alike = self.twins.iter().all(|twin| on(twin) == own);
            let cut = cut.iter().any(|cut| cut.places.contains(&held));
            let link = own.filter(|_| alike && !cut).unwrap_or_else(|| ids.link());
            links.insert(held, link);
        }
        let unlinked = self.twins.iter().any(|twin| {
            let link = view.groups[twin.group].link_id.as_deref();
            link.is_none_or(str::is_empty)
        });
        let own_link = unlinked.then(|| ids.link());
        let linked: Vec<bool> = self
            .twins
            .iter()
            .map(|twin| {
                let link = view.groups[twin.group].link_id.as_deref();
                link.is_some_and(|link| !link.is_empty())
            })
            .collect();

        let name = format!("prefab:{}@{}", self.prefab, source.version);
        let prefab = View::of(&source.document);
        for ((&node, frame), linked) in nodes.iter().zip(&self.frames).zip(linked) {
            session.run.set_key(node, TB_NAME_KEY, &name)?;
            if let Some(link) = own_link.as_ref().filter(|_| !linked) {
                session.run.set_key(node, LINK_KEY, link)?;
            }
            if self.over.is_none() {
                let run = &mut session.run;
                let placed = run
                    .entity(node)
                    .and_then(|e| e.property("_tb_transformation"));
                if placed.is_some() {
                    run.unset_key(node, "_tb_transformation")?;
                }
                run.transform_group(node, frame)?;
            }
            let mut inner =
                |group: usize, stood: Option<(u64, Option<&str>)>| -> Result<Ids, String> {
                    let link = links[&places[group]].clone();
                    Ok(match stood {
                        Some((id, _)) => (id, link),
                        None => (fresh(ids)?.0, link),
                    })
                };
            let how = Rebuild {
                node,
                frame: *frame,
                keeps: Keeps::Every,
                ids: &mut inner,
                named: None,
            };
            rebuild(session, &prefab, how)?;
        }
        Ok(())
    }

    /// Say which links the run cut, in the map and in the prefab.
    fn say_links(&self, session: &mut Session<'_>, read: &View<'_>, source: &Source) {
        let view = &session.index.view;
        let mut notes = Vec::new();
        for cut in cuts(view, &self.twins) {
            let names = cut.places.iter().map(|&place| {
                let group = self.twins[0].groups[place];
                session.describe(ObjectId::Group(group))
            });
            let names: Vec<String> = names.collect();
            let link = &cut.link;
            if cut.outside.is_empty() {
                let kept = match self.over {
                    None => "; the prefab keeps it",
                    Some(_) => "",
                };
                notes.push(format!(
                    "`link:{link}` was cut in the map: it ties {} to each other, and in an \
                     instance each follows only its counterparts in the instance's own copies\
                     {kept}",
                    names.join(" and ")
                ));
            } else {
                notes.push(format!(
                    "`link:{link}` was cut at {}: {} inside it no longer follow{} the groups \
                     outside",
                    session.describe(ObjectId::Group(self.twins[0].group)),
                    names.join(", "),
                    if names.len() == 1 { "s" } else { "" }
                ));
            }
        }
        if self.over.is_some() {
            let now = links_inside(&View::of(&source.document));
            for (link, names) in links_inside(read) {
                if !now.iter().any(|(held, _)| *held == link) {
                    notes.push(format!(
                        "`link:{link}` was cut in the prefab: it tied {} to each other, which no \
                         instance keeps",
                        names.join(" and ")
                    ));
                }
            }
        }
        session.notes.notes.extend(notes);
    }

    fn say_scripts(&self, session: &mut Session<'_>, file: &Path) -> Result<(), String> {
        let view = &session.index.view;
        let was = self
            .twins
            .iter()
            .map(|twin| view.groups[twin.group].name.as_str());
        let was: Vec<&str> = was.collect();
        let warnings = taken::warnings(&session.index, file, &was, &self.prefab)?;
        session.notes.warnings.extend(warnings);
        Ok(())
    }

    /// Say what `place` takes, and where each copy stood and stands.
    fn say_copies(&self, session: &mut Session<'_>, file: &Path, source: &Source) {
        let parameters = listed(&View::of(&source.document));
        if !parameters.is_empty() {
            let list = parameters.join(", ");
            let note = format!("`place` takes {list}, each here with the prefab's value");
            session.notes.notes.push(note);
        }
        let before = &session.index.view;
        let after = View::of(&session.run.doc);
        let node = |group: usize| before.document.entities[before.groups[group].source].id;
        let now = self
            .twins
            .iter()
            .filter_map(|twin| match after.object_at(node(twin.group)) {
                Some(ObjectId::Group(now)) => Some((twin.group, now)),
                _ => None,
            });
        let now: Vec<(usize, usize)> = now.collect();
        let groups: Vec<usize> = now.iter().map(|&(_, now)| now).collect();
        let definitions = &session.opening.definitions;
        let sound = source.as_rebuilt(&after, &groups, file, definitions);
        let mut notes = Vec::new();
        for (&(was, now), sound) in now.iter().zip(sound) {
            let named = session.describe(ObjectId::Group(was));
            if self.over.is_some() {
                let text = |view: &View<'_>, group: usize| {
                    let bounds = view.groups[group].bounds.as_ref();
                    bounds.map_or("nothing".to_string(), bounds_text)
                };
                let (was, now) = (text(before, was), text(&after, now));
                notes.push(match was == now {
                    true => format!("{named} spans {now}, as before"),
                    false => format!("{named} spanned {was} and now spans {now}"),
                });
            }
            if !sound {
                notes.push(format!(
                    "{named} loses a texture alignment that a Standard map cannot state off the \
                     quarter turns, so it may read as edited once the prefab changes"
                ));
            }
        }
        session.notes.notes.extend(notes);
    }
}
