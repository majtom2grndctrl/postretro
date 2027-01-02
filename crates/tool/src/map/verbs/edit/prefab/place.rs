//! `place`: an instance of a prefab, on a link of its own, with its pivot at
//! a point and a value of its own for any parameter given.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::Path;
use std::rc::Rc;

use glam::{DMat3, DVec3};

use super::super::add::last_child;
use super::super::exact_args;
use super::super::grid_test::off_grid;
use super::super::group_ids::GroupIds;
use super::super::set::{suggest, unwritable};
use super::super::{Map, Opening, Session};
use super::contents::Kept;
use super::instance::{self, Stand};
use super::protect::{undeclared, unprotectable};
use super::steps::Steps;
use crate::map::document::{Document, NodeId};
use crate::map::exact::ExactMotion;
use crate::map::fgd::{Definitions, ValueCheck, check_value};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::merge_brushes::linked::{Motion, parse_placement};
use crate::map::prefab::{
    Adopt, Edit, Holders, InstanceLink, InstanceName, Keeps, Library, Parameter, Reason, Source,
    State, Unusable, instance_links_with, is_allowed, listed, parameters, prefab_of_file,
};
use crate::map::select::suggest::close_matches;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::containers::{
    GROUP_CLASS, ID_KEY, LAYER_KEY, LINK_KEY, TB_NAME_KEY, TYPE_KEY,
};
use crate::map::view::{DEFAULT_LAYER, ObjectId, View};

/// How far two frames may be apart and still be one place: far over what
/// TrenchBroom's six digits lose, and under the smallest grid step.
const SAME_PIVOT: f64 = 0.0625;
const SAME_TURN: f64 = 1e-3;

pub(in crate::map::verbs::edit) fn place<'a>(
    args: &Args,
    map: &'a Map,
) -> Result<Session<'a>, Refusal> {
    let (prefab, given) = args
        .positionals
        .split_first()
        .ok_or_else(|| usage("place needs a prefab"))?;
    if !is_allowed(prefab) {
        return Err(usage(format!(
            "`{prefab}` is no prefab's name, which is what its file in `prefabs/` is called \
             before `.prefab.map`"
        )));
    }
    let given: Vec<(&str, &str)> = given
        .iter()
        .map(|word| {
            let parted = word.split_once('=');
            let (name, value) = parted
                .filter(|(name, _)| name.contains('.'))
                .ok_or_else(|| usage(format!("place takes <label>.<key>=<value>, not `{word}`")))?;
            match unwritable(value) {
                Some(reason) => Err(usage(format!("`{word}`: {reason}"))),
                None => Ok((name, value)),
            }
        })
        .collect::<Result<_, Refusal>>()?;
    let at = args
        .value("--at")
        .ok_or_else(|| usage("place needs --at x,y,z, where the prefab's pivot goes"))?;
    let at = exact_args::point("place: --at", at)?;
    let turn = match args.value("--rotate") {
        None | Some("0") => DMat3::IDENTITY,
        Some("90") => DMat3::from_cols(DVec3::Y, DVec3::NEG_X, DVec3::Z),
        Some("180") => DMat3::from_cols(DVec3::NEG_X, DVec3::NEG_Y, DVec3::Z),
        Some("270") => DMat3::from_cols(DVec3::NEG_Y, DVec3::X, DVec3::Z),
        Some(typed) => {
            return Err(usage(format!(
                "place: --rotate takes 0, 90, 180 or 270, not `{typed}`"
            )));
        }
    };
    let motion = ExactMotion::turning(&turn)
        .expect("a turn between axes")
        .shifted_by(at);
    let grid = exact_args::grid("place", args.value("--grid"))?;

    let opening = map.open()?;
    let mut session = Session::new(opening, args);
    // A recipe reads its words first, against no map.
    if opening.unread {
        return Ok(session);
    }
    let file = Path::new(&opening.input.typed);
    let typed = shell_word(&opening.input.typed).into_owned();
    if let Some(own) = prefab_of_file(file) {
        let reason = Reason::InPrefabFile {
            prefab: own,
            map: typed,
        };
        session.problems.push(reason.to_string());
        return Ok(session);
    }
    let library = Library::of_map(file);
    let source = Source::read(
        &library,
        prefab,
        opening.document(),
        file,
        &opening.definitions,
    );
    let mut source = match source {
        Ok(source) => source,
        Err(unusable) => {
            let reason = unused(&library, &opening.definitions, prefab, &typed, unusable);
            session.problems.push(reason.to_string());
            return Ok(session);
        }
    };

    let frame = motion.approx();
    let links = instance_links_with(&session.index, file, &opening.definitions, &|_| true);
    refuse_standing(&mut session, &links, prefab, &frame, &typed);
    give(&mut session, &mut source.document, &library, prefab, &given);
    let view = View::of(&source.document);
    if let Some(step) = &grid {
        let brushes = view.document.entities.iter().flat_map(|e| &e.brushes);
        let off = brushes.filter_map(|brush| off_grid(brush, &motion, step));
        for off in off {
            let path = library.shown(prefab);
            session.problems.push(format!("{path}: {off}"));
        }
    }
    if !session.problems.is_empty() {
        return Ok(session);
    }

    let name = source.instance_name(prefab);
    match write(&mut session, &view, &name, prefab, &frame) {
        Ok(instance) => session.placed = Some(instance),
        Err(reason) => {
            session.problems.push(reason);
            return Ok(session);
        }
    }
    for (link, names) in instance::links_inside(&view) {
        session.notes.notes.push(format!(
            "`link:{link}` was cut: it ties {} to each other in the prefab, and in an instance \
             each follows only its counterparts in the instance's own copies",
            names.join(" and ")
        ));
    }
    let outdated = links.iter().filter(|link| link.state == State::Outdated);
    let mut outdated: Vec<&str> = outdated.map(|link| link.prefab.as_str()).collect();
    outdated.sort_unstable();
    outdated.dedup();
    for outdated in outdated {
        session.notes.notes.push(format!(
            "the map holds an outdated instance of `{outdated}`; `update-prefabs {outdated} \
             {typed}` rebuilds it"
        ));
    }
    Ok(session)
}

/// Why `prefab` places nothing in the map typed as `map`.
fn unused(
    library: &Library,
    definitions: &Rc<Definitions>,
    prefab: &str,
    map: &str,
    unusable: Unusable,
) -> Reason {
    let path = shell_word(&library.shown(prefab)).into_owned();
    match unusable {
        Unusable::Missing => {
            let names = library.names();
            let mut close = String::new();
            suggest(
                &mut close,
                &close_matches(prefab, names.iter().map(String::as_str)),
            );
            if close.is_empty() {
                close = match names.is_empty() {
                    true => ".".to_string(),
                    false => format!("; there are `{}`.", names.join("`, `")),
                };
            }
            Reason::NoPrefab {
                prefab: prefab.to_string(),
                path,
                close,
                way: way_to_one(library, definitions, prefab),
            }
        }
        Unusable::BadName => Reason::BadName {
            name: prefab.to_string(),
        },
        Unusable::Unread(why) => Reason::UnreadPrefab { path, why },
        Unusable::OtherFormat { prefab, map: ours } => Reason::OtherFormat {
            path,
            theirs: prefab.header_name().to_string(),
            map: map.to_string(),
            ours: ours.header_name().to_string(),
        },
        Unusable::Refused(why) => Reason::HeldBack { path, why },
    }
}

/// How there comes to be a prefab `prefab`, which has no file.
fn way_to_one(library: &Library, definitions: &Rc<Definitions>, prefab: &str) -> String {
    const GIT: &str = "back from git; where git has none,";
    // What keeps the mod's maps from being read is `extract`'s to refuse.
    let holders = Holders::of(library).ok();
    let maps = holders.as_ref().map(|holders| holders.of_prefab(prefab));
    let maps = maps.unwrap_or_default();
    let Some(first) = maps.first() else {
        return format!(
            "Get it {GIT} `extract <map> <group> --name {prefab} --pivot <x,y,z>` makes one from a \
             group"
        );
    };
    let adopt = holders.and_then(|holders| Adopt::in_mod(&holders, definitions, prefab));
    let made = match adopt {
        Some(adopt) => adopt.says("makes it from one of them"),
        None => format!(
            "`check {}` names the `extract` that keeps what they hold",
            shell_word(first)
        ),
    };
    let maps = maps.join(" and ");
    format!("Instances of it stand in {maps}. Get that file {GIT} {made}")
}

/// Refuse a second instance of `prefab` at `frame`: nothing drawn tells two
/// apart. One scaled, or whose place is lost, is there to be replaced.
fn refuse_standing(
    session: &mut Session<'_>,
    links: &[InstanceLink],
    prefab: &str,
    frame: &Motion,
    map: &str,
) {
    let view = &session.index.view;
    let stands = links
        .iter()
        .flat_map(|link| &link.copies)
        .filter(|copy| !matches!(copy.edit, Some(Edit::Scaled | Edit::PlaceLost(_))))
        .map(|copy| copy.group)
        .filter(|&group| {
            let name = InstanceName::read(&view.groups[group].name);
            name.is_some_and(|name| name.prefab == prefab)
        })
        .find(|&group| {
            let entity = &view.document.entities[view.groups[group].source];
            let held = match entity.property("_tb_transformation") {
                Some(text) => parse_placement(text).and_then(|placed| Motion::placed(&placed)),
                None => Some(Motion::shift(DVec3::ZERO)),
            };
            held.is_some_and(|held| {
                held.translation.abs_diff_eq(frame.translation, SAME_PIVOT)
                    && held.rotation.abs_diff_eq(frame.rotation, SAME_TURN)
            })
        });
    if let Some(group) = stands {
        let descriptor = session.index.descriptor(ObjectId::Group(group));
        let reason = Reason::Stands {
            instance: shell_word(descriptor).into_owned(),
            holder: shell_word(&format!("{descriptor}/label:<label>")).into_owned(),
            prefab: prefab.to_string(),
            map: map.to_string(),
        };
        session.problems.push(reason.to_string());
    }
}

/// Put each value `given`, by `<label>.<key>`, in the prefab as it is to be
/// placed. Values are in the prefab's own frame.
fn give(
    session: &mut Session<'_>,
    document: &mut Document,
    library: &Library,
    prefab: &str,
    given: &[(&str, &str)],
) {
    let mut values: Vec<(usize, String, &str)> = Vec::new();
    let opening: &Opening = session.opening;
    let view = View::of(document);
    let held = parameters(&view);
    for &(name, value) in given {
        let Some(parameter) = held.iter().find(|parameter| parameter.name() == name) else {
            let path = library.shown(prefab);
            session.problems.push(no_parameter(
                document,
                &opening.definitions,
                prefab,
                &path,
                name,
            ));
            continue;
        };
        let entity = view.entity(parameter.entity);
        let class_use = opening.definitions.of_entity(entity);
        let decl = class_use.found.and_then(|class| class.key(&parameter.key));
        match decl.map(|decl| check_value(decl, value)) {
            None | Some(ValueCheck::Fine) => {}
            Some(ValueCheck::Warn(message)) => session
                .notes
                .warn_once(format!("warning: `{name}`: {message}; written anyway")),
            Some(ValueCheck::Refuse(message)) => session.problems.push(format!(
                "`{name}` cannot be {value:?}: {message}{}",
                class_use.unread()
            )),
        }
        let source = view.entities[parameter.entity].source;
        values.push((source, parameter.key.clone(), value));
    }
    for (source, key, value) in values {
        document.entities[source].edit().set_property(&key, value);
    }
}

/// Why `name` is no parameter of the prefab in `document`, whose file is
/// `path`, and what would make it one.
fn no_parameter(
    document: &Document,
    definitions: &Definitions,
    prefab: &str,
    path: &str,
    name: &str,
) -> String {
    let index = Index::build(document);
    let view = &index.view;
    let labels = (0..view.entities.len()).map(|at| (at, view.entity(at).property("label")));
    let own = labels
        .filter_map(|(at, label)| Some((at, label?, name.strip_prefix(label?)?.strip_prefix('.')?)))
        .filter(|(_, _, key)| !key.is_empty())
        .max_by_key(|(_, label, _)| label.len());
    let held = parameters(view);
    let names: Vec<String> = held.iter().map(Parameter::name).collect();
    let mut close = close_matches(name, names.iter().map(String::as_str));
    let mut problem = match own {
        None => format!("prefab `{prefab}` has no parameter `{name}`"),
        Some((at, label, key)) => {
            let entity = view.entity(at);
            let class_use = definitions.of_entity(entity);
            let unknown = undeclared(&class_use, entity, key);
            let class = class_use.found.filter(|_| unknown);
            let meant = class.map_or_else(Vec::new, |class| class.close_keys(key));
            if let Some(reason) = unprotectable(key) {
                close.clear();
                format!("prefab `{prefab}` takes no value for `{key}` on `{label}`: {reason}")
            } else if meant.is_empty() {
                let mut steps = Steps::new(definitions);
                steps.protect(&index, path, at, key);
                format!(
                    "prefab `{prefab}` does not protect `{key}` on `{label}`, so no instance keeps \
                     a value of its own; {} makes it a parameter",
                    steps.text()
                )
            } else {
                close = meant.iter().map(|key| format!("{label}.{key}")).collect();
                format!(
                    "`{label}` in prefab `{prefab}` has no key `{key}`, and `{}` declares none{}",
                    entity.classname(),
                    class_use.unread()
                )
            }
        }
    };
    if !close.is_empty() {
        suggest(&mut problem, &close);
    } else if names.is_empty() {
        problem.push_str("; it has none");
    } else {
        problem.push_str(&format!("; it takes {}", listed(view).join(", ")));
    }
    problem
}

/// Write the instance after the last object of the default layer.
fn write(
    session: &mut Session<'_>,
    prefab: &View<'_>,
    name: &str,
    called: &str,
    frame: &Motion,
) -> Result<NodeId, String> {
    let mut ids = GroupIds::of(session);
    let id = ids.next("prefab instance")?;
    let link = ids.link();
    let inner = instance::fresh_ids(&mut ids, prefab)?;
    let mut properties = vec![
        ("classname", GROUP_CLASS.to_string()),
        (TYPE_KEY, "_tb_group".to_string()),
        (TB_NAME_KEY, name.to_string()),
        (ID_KEY, id.to_string()),
        (LINK_KEY, link),
    ];
    let view = &session.index.view;
    let layer = view.layers.first().and_then(|layer| layer.id);
    properties.extend(layer.map(|id| (LAYER_KEY, id.to_string())));
    let properties = properties
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect();
    let position = last_child(&session.index, DEFAULT_LAYER, |_| true)
        .and_then(|id| session.run.entity_position(id))
        .map_or(usize::MAX, |at| at + 1);
    let entity = session.run.doc.new_entity(properties);
    let node = entity.id;
    session.run.insert_entity(position, entity);
    session.run.transform_group(node, frame)?;
    let stand = Stand {
        node,
        id,
        frame: *frame,
        inner: &inner,
        kept: &Kept::default(),
        keeps: Keeps::Protected,
    };
    let named = format!("the new instance of `{called}`");
    instance::fill(session, prefab, &stand, Some(&named))?;
    Ok(node)
}
