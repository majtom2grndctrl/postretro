//! `extract`: a group written to a prefab file, its copies made instances of
//! it where they stand; with `--overwrite`, an edited instance saved over its
//! own prefab; with `--adopt`, the missing file of an instance's prefab.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use super::super::beside::Beside;
use super::super::chain::{Chain, How};
use super::super::containers::carry::not_a_group;
use super::super::group_ids::GroupIds;
use super::super::{Links, Map, Seams, Session};
use super::contents::Ids;
use super::instance::fresh;
use super::rebuild::{Rebuild, rebuild};
use super::saved::{Made, Saved};
use super::twins::{Twin, cuts, ties, twins};
use crate::map::dialect::Dialect;
use crate::map::document::{Document, NodeId};
use crate::map::index::descriptor::shell_word;
use crate::map::merge_brushes::linked::Motion;
use crate::map::output::Output;
use crate::map::prefab::{
    Adopt, Here, Holders, InstanceLink, Keeps, Library, Pairs, Reason, Source, State,
    instance_around, instance_links_with, instances, is_allowed, placed, prefab_of_file,
    protected_keys, refused_in, stands_square,
};
use crate::map::protected;
use crate::map::save;
use crate::map::verbs::args::Args;
use crate::map::verbs::new::{empty_map, game_of};
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::containers::{LINK_KEY, TB_NAME_KEY};
use crate::map::view::{ObjectId, View};

mod adopt;
mod asked;
mod says;
mod severed;
mod takes;
mod unfinished;

use asked::Asked;
pub(crate) use takes::Takes;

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
    let first = opening.document();
    let mut session = Session::new(opening, args);
    let object = session.select_one(&args.positionals)?;
    let group = match object {
        ObjectId::Group(group) => Some(group),
        _ => {
            not_a_group(&mut session, "extract", object);
            None
        }
    };
    // A note resolved goes in a step before, so that neither the prefab nor
    // any copy is made of a map that holds it. One that refuses is told with
    // what speaks against the rest.
    session.resolve()?;
    let resolved = args.value("--resolve").is_some() && session.problems.is_empty();
    let mut prefab = None;
    if !resolved {
        prefab = group.and_then(|group| planned(&mut session, group, &asked, first));
    }
    let node = session.index.view.node_of(object);
    let (step, read) = session.close()?;
    let (opened, opening) = map.read().expect("the verb read the map");
    let rebuilt = |prefab: &Option<Beside>| {
        let updated = prefab.iter().flat_map(|beside| &beside.updated);
        updated.copied().collect::<Vec<_>>()
    };
    let mut chain = Chain::of_one(opening, read).updating(rebuilt(&prefab));
    chain.take(None, step);
    if resolved {
        let mut session = Session::new(chain.standing(), args).resolved();
        let group = node.and_then(|node| session.index.view.object_at(node));
        let Some(ObjectId::Group(group)) = group else {
            unreachable!("only the note went");
        };
        prefab = planned(&mut session, group, &asked, first);
        let (step, _) = session.close()?;
        chain = chain.updating(rebuilt(&prefab));
        chain.take(None, step);
    }
    chain.finish(opened, &How::of(args), seams, prefab)
}

/// [`plan`], with what speaks against it among the session's problems.
fn planned(
    session: &mut Session<'_>,
    group: usize,
    asked: &Asked,
    first: &Document,
) -> Option<Beside> {
    plan(session, group, asked, first).unwrap_or_else(|reasons| {
        session.problems.extend(reasons);
        None
    })
}

/// What the run writes, once nothing speaks against it.
struct Plan {
    prefab: String,
    /// The prefab as read; `None` for a new one.
    over: Option<save::Opened>,
    /// Whether the copies were its instances before.
    were_instances: bool,
    /// The copies, the selected one first.
    twins: Vec<Twin>,
    /// Per copy, the prefab's frame onto the map.
    frames: Vec<Motion>,
    /// The keys each entity of the selected copy protects in the prefab.
    protected: HashMap<usize, Vec<String>>,
}

/// Plan the prefab and rewrite each copy of `group` in the session; `None`
/// where the prefab holds what the instance does. `first` is the map on disk.
fn plan(
    session: &mut Session<'_>,
    group: usize,
    asked: &Asked,
    first: &Document,
) -> Result<Option<Beside>, Vec<String>> {
    let one = |reason: String| vec![reason];
    let opening = session.opening;
    let typed = opening.input.typed.as_str();
    let file = Path::new(typed);
    let map = shell_word(typed).into_owned();
    let library = Library::of_map(file);
    let named = session.describe(ObjectId::Group(group));

    let mut over = None;
    let prefab = match asked {
        Asked::Adopt => adopt::adopted(session, group, file, &map, &library).map_err(one)?,
        Asked::New { name, .. } => {
            refuse_place(session, group, file, &map).map_err(|reason| one(reason.to_string()))?;
            refuse_name(session, &library, name).map_err(one)?;
            name.clone()
        }
        Asked::Overwrite => {
            refuse_place(session, group, file, &map).map_err(|reason| one(reason.to_string()))?;
            let link = overwritten(session, group, file, &map, &library).map_err(one)?;
            let Some(link) = link else {
                return Ok(None);
            };
            over.insert(link).prefab.clone()
        }
    };
    refuse_turned(session, group, asked, &map).map_err(|reason| one(reason.to_string()))?;

    let (view, links) = (&session.index.view, &session.links);
    let twins = twins(view, links, group).map_err(one)?;
    if let Asked::Adopt = asked {
        adopt::refuse_copies(session, &twins, &prefab, &map).map_err(one)?;
    }
    refuse_names(session, group, &twins, asked, &map).map_err(|reason| one(reason.to_string()))?;
    refuse_nested(&session.index.view, &session.links, group).map_err(one)?;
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

    let frames = match asked {
        Asked::New { pivot, .. } => {
            let frame = Motion::shift(*pivot);
            let frames = twins.iter().map(|twin| twin.motion.after(&frame).tidy());
            frames.collect()
        }
        Asked::Overwrite | Asked::Adopt => {
            let view = &session.index.view;
            let frames = twins.iter().map(|twin| {
                let lost = |_| {
                    let copy = session.describe(ObjectId::Group(twin.group));
                    format!("the place of {copy}, a copy of {named}, does not read")
                };
                placed(view, twin.group).map_err(lost)
            });
            frames.collect::<Result<_, _>>().map_err(one)?
        }
    };
    let opened = over
        .is_some()
        .then(|| save::open(&library.path(&prefab)))
        .transpose()
        .map_err(one)?;
    let plan = Plan {
        prefab,
        over: opened,
        were_instances: !matches!(asked, Asked::New { .. }),
        protected: protected_in(session, &twins),
        twins,
        frames,
    };
    plan.written(session, file, &library, first)
        .map(Some)
        .map_err(one)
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
    let Some(instance) = instance_around(view, &instances, group) else {
        return Ok(());
    };
    let around: Vec<usize> = view.enclosing_groups(ObjectId::Group(group)).collect();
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
fn refuse_name(session: &Session<'_>, library: &Library, name: &str) -> Result<(), String> {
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
    let holders = Holders::of(library)?;
    let held = holders.of_prefab(name);
    let prefab = name.to_string();
    if !held.is_empty() {
        let typed = session.opening.input.typed.as_str();
        let definitions = &session.opening.definitions;
        let adopt = Adopt::of(&session.index, typed, library, definitions, name).map(|adopt| {
            let made = adopt.says("makes it from one of them");
            format!("; where git has none, {made}")
        });
        let reason = Reason::NameHeld {
            prefab,
            path: file,
            maps: held.join(" and "),
            adopt: adopt.unwrap_or_default(),
        };
        return Err(reason.to_string());
    }
    match holders.unread.into_iter().next() {
        Some((map, why)) => Err(Reason::UnreadMap { prefab, map, why }.to_string()),
        None => Ok(()),
    }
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
        let lacks = "has no prefab to save over".to_string();
        return Err(Reason::NoInstance {
            group: named,
            lacks,
            map,
        }
        .to_string());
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
    if link.state != State::Edited || !link.rebuilds() {
        let typed = session.opening.input.typed.as_str();
        let here = Here::new(&session.index, typed, library, definitions);
        let says = link.says(&here, None);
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

/// Refuse a group turned off the quarter turns, and name a copy that is not.
fn refuse_turned(
    session: &Session<'_>,
    group: usize,
    asked: &Asked,
    map: &str,
) -> Result<(), Reason> {
    let view = &session.index.view;
    if stands_square(view, group) {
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
            && stands_square(view, other)
    });
    let way = match other {
        Some(other) => {
            let (other, options) = (named(other), asked.options());
            format!(
                "{other} is on its link and stands square, so `extract {map} {other} {options}` \
                 saves the same contents"
            )
        }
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
    let mut names: Vec<String> = Vec::new();
    for place in named_apart(view, twins) {
        for twin in twins {
            let named = &view.groups[twin.groups[place]].name;
            names.push(format!("\"{named}\" in {}", shell(twin.group)));
        }
    }
    if names.is_empty() {
        return Ok(());
    }
    let unlink = ties(session, group, twins).into_iter().map(shell);
    let named = shell(group);
    Err(Reason::NamesDiffer {
        names: names.join(", "),
        unlink: format!("unlink {map} {}", unlink.collect::<Vec<_>>().join(" ")),
        extract: format!("extract {map} {named} {}", asked.options()),
        group: named,
    })
}

/// Which groups inside, by place, the copies name differently.
fn named_apart(view: &View<'_>, twins: &[Twin]) -> Vec<usize> {
    let name = |group: usize| view.groups[group].name.as_str();
    let differ = |&place: &usize| {
        let mut others = twins.iter().map(|twin| twin.groups[place]);
        others.any(|other| name(other) != name(twins[0].groups[place]))
    };
    (0..twins[0].groups.len()).filter(differ).collect()
}

/// Refuse a group on a link that nests, or in a linked room on one: an edit
/// cannot reach every copy alike.
fn refuse_nested(view: &View<'_>, links: &Links, group: usize) -> Result<(), String> {
    let around = view.enclosing_groups(ObjectId::Group(group));
    for held in std::iter::once(group).chain(around) {
        links.touch_instance(view.document, held)?;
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
        first: &Document,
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
        self.refuse_severed(session, &read, &saved)
            .map_err(|reason| reason.to_string())?;
        let text = saved.finished.text.replace("\r\n", "\n");
        let text = text.replace('\n', document.newline);
        let prefab = Document::parse(text).map_err(|error| error.to_string())?;
        let source = Source::of(prefab, file, &opening.definitions);

        self.rebuild(session, &mut ids, &source, &saved.groups)?;
        self.say_links(session, &View::of(&read), &source);
        self.say_scripts(session, file)?;
        self.say_overruled(session);
        self.say_copies(session, file, &source);
        self.say_lost(session, &library.shown(&self.prefab), &saved.lost);
        if self.were_instances && self.over.is_none() {
            self.say_adopted(session, file, library, &source);
        }

        let shown = library.shown(&self.prefab);
        let if_map_fails = self.unfinished(session, file, &source, first, &shown);
        let marker = |twin: &Twin| session.index.view.node_of(ObjectId::Group(twin.group));
        let updated = match self.were_instances {
            true => self.twins.iter().filter_map(marker).collect(),
            false => HashSet::new(),
        };
        Ok(Beside {
            path: library.path(&self.prefab),
            file: shown,
            opened: self.over,
            read,
            finished: saved.finished,
            prefab: self.prefab,
            source,
            updated,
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

        let name = source.instance_name(&self.prefab);
        let prefab = View::of(&source.document);
        let twins = self.twins.iter().zip(&self.frames);
        for (((twin, frame), &node), linked) in twins.zip(&nodes).zip(linked) {
            session.run.set_key(node, TB_NAME_KEY, &name)?;
            if let Some(link) = own_link.as_ref().filter(|_| !linked) {
                session.run.set_key(node, LINK_KEY, link)?;
            }
            if !self.were_instances {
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
            let view = &session.index.view;
            let how = Rebuild {
                node,
                frame: *frame,
                keeps: Keeps::Every,
                pairs: &Pairs::in_instance(&prefab, view, twin.group, frame),
                ids: &mut inner,
                named: None,
            };
            rebuild(session, &prefab, how)?;
        }
        Ok(())
    }
}
