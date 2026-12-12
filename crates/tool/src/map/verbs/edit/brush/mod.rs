//! `brush box|convex|ramp|stairs|cylinder|room`: make brushes from typed
//! corners and points, exactly. Each new brush goes after the last brush of
//! worldspawn, or of the group, layer or brush entity `--into` names, and
//! into every instance of a link that is an exact translation of that one.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod shapes;
#[cfg(test)]
mod tests;

use num_traits::Signed;

use super::exact_args::{
    axis_texture, bounds_text, corners, grid, number, off_grid, plane_direction, point,
    texture_warning, unwritable_texture,
};
use super::{Seams, Session, open};
use crate::map::document::NodeId;
use crate::map::edit::lock::shape_of_faces;
use crate::map::exact::{Dialect, Plane, Q, Solid, faces, new_surface};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::{Refusal, usage};
use crate::map::view::ObjectId;
use shapes::Rise;

/// The shapes `brush` makes.
pub(super) const SHAPES: &[&str] = &["box", "convex", "ramp", "stairs", "cylinder", "room"];

/// The textures a run gives new faces: one name, and overrides by axis.
pub(super) struct Textures {
    pub(super) default: String,
    /// `(axis, positive, name)`.
    pub(super) by_axis: Vec<(usize, bool, String)>,
}

impl Textures {
    pub(super) fn for_plane(&self, plane: &Plane) -> &str {
        plane_direction(plane)
            .and_then(|(axis, positive)| {
                self.by_axis
                    .iter()
                    .rev()
                    .find(|held| held.0 == axis && held.1 == positive)
            })
            .map_or(self.default.as_str(), |held| held.2.as_str())
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.default.as_str())
            .chain(self.by_axis.iter().map(|held| held.2.as_str()))
    }
}

pub(super) fn brush(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let mut positionals = args.positionals.iter();
    let shape = positionals
        .next()
        .ok_or_else(|| usage(format!("brush needs a shape: {}", SHAPES.join(", "))))?
        .clone();
    if !SHAPES.contains(&shape.as_str()) {
        return Err(usage(format!(
            "brush: unknown shape `{shape}`; one of {}",
            SHAPES.join(", ")
        )));
    }
    let verb = format!("brush {shape}");
    let path = positionals
        .next()
        .ok_or_else(|| usage(format!("{verb} needs a map")))?
        .clone();
    let (words, texture_words): (Vec<String>, Vec<String>) = positionals
        .cloned()
        .partition(|word| axis_texture(word).is_none());
    let default = args
        .value("--texture")
        .ok_or_else(|| usage(format!("{verb} needs --texture <name>")))?
        .to_string();
    let textures = Textures {
        default,
        by_axis: texture_words
            .iter()
            .filter_map(|word| axis_texture(word))
            .map(|(axis, positive, name)| (axis, positive, name.to_string()))
            .collect(),
    };
    let grid = grid(&verb, args.value("--grid"))?;
    let mut notes = Vec::new();
    let solids = plan(&verb, &shape, &words, args, &grid, &mut notes)?;

    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    session.notes.notes.extend(notes);
    for name in textures.names() {
        if let Some(reason) = unwritable_texture(name) {
            session.problems.push(reason);
        } else if let Some(warning) = texture_warning(&sizes, name)
            && !session.notes.warnings.contains(&warning)
        {
            session.notes.warnings.push(warning);
        }
    }
    let Some(container) = container(&mut session, args.value("--into"))? else {
        return session.finish(seams);
    };
    let dialect = Dialect::of(session.run.before);
    for solid in solids {
        add(&mut session, container, &solid, &textures, dialect, &grid);
    }
    session.finish(seams)
}

/// The solids `shape` makes from the typed words and options.
fn plan(
    verb: &str,
    shape: &str,
    words: &[String],
    args: &Args,
    grid: &Option<Q>,
    notes: &mut Vec<String>,
) -> Result<Vec<Solid>, Refusal> {
    let refused =
        |message: String| Refusal::failure(None, crate::map::output::Failure::Refused(message));
    let one_box = || -> Result<_, Refusal> {
        match words {
            [typed] => corners(verb, typed),
            _ => Err(usage(format!("{verb} needs one box x,y,z..x,y,z"))),
        }
    };
    let rise = || -> Result<Rise, Refusal> {
        let typed = args
            .value("--rise")
            .ok_or_else(|| usage(format!("{verb} needs --rise +x, -x, +y or -y")))?;
        Rise::parse(typed).ok_or_else(|| {
            usage(format!(
                "{verb}: --rise takes +x, -x, +y or -y, not `{typed}`"
            ))
        })
    };
    let count = |option: &str, least: u32| -> Result<u32, Refusal> {
        let typed = args
            .value(option)
            .ok_or_else(|| usage(format!("{verb} needs {option} <n>")))?;
        match typed.parse::<u32>() {
            Ok(n) if n >= least => Ok(n),
            _ => Err(usage(format!(
                "{verb}: {option} takes a whole number from {least}"
            ))),
        }
    };
    let solids = match shape {
        "box" => {
            let (low, high) = one_box()?;
            vec![shapes::cuboid(&low, &high).map_err(refused)?]
        }
        "convex" => {
            let points = words
                .iter()
                .map(|word| point(verb, word))
                .collect::<Result<Vec<_>, _>>()?;
            let (solid, dropped) = shapes::convex(&points).map_err(refused)?;
            notes.extend(dropped);
            vec![solid]
        }
        "ramp" => {
            let (low, high) = one_box()?;
            vec![shapes::ramp(&low, &high, rise()?).map_err(refused)?]
        }
        "stairs" => {
            let (low, high) = one_box()?;
            shapes::stairs(&low, &high, rise()?, count("--steps", 1)?).map_err(refused)?
        }
        "cylinder" => {
            let (low, high) = one_box()?;
            let axis = match args.value("--axis") {
                Some("x") => 0,
                Some("y") => 1,
                Some("z") | None => 2,
                Some(other) => {
                    return Err(usage(format!(
                        "{verb}: --axis takes x, y or z, not `{other}`"
                    )));
                }
            };
            vec![shapes::cylinder(&low, &high, axis, count("--sides", 3)?, grid).map_err(refused)?]
        }
        "room" => {
            let (low, high) = one_box()?;
            let typed = args
                .value("--wall")
                .ok_or_else(|| usage(format!("{verb} needs --wall <thickness>")))?;
            let wall = number(verb, typed)?;
            if !wall.is_positive() {
                return Err(usage(format!("{verb}: --wall takes a thickness above 0")));
            }
            shapes::room(&low, &high, &wall).map_err(refused)?
        }
        _ => unreachable!("shapes are checked first"),
    };
    Ok(solids)
}

/// Where new brushes go: the entity whose brushes they join, and that
/// entity as read, for its linked instances.
#[derive(Debug, Clone, Copy)]
struct Container {
    entity: NodeId,
    /// Document entity index, as read.
    source: usize,
}

/// `--into`'s group, layer or brush entity, or worldspawn. A container that
/// is a locked region's own refuses whatever `--force-lock` says. `None`
/// when the run already refuses.
fn container(session: &mut Session<'_>, into: Option<&str>) -> Result<Option<Container>, Refusal> {
    let view = &session.index.view;
    let source = match into {
        None => match view.worldspawn {
            Some(source) => source,
            None => {
                session
                    .problems
                    .push("the map has no worldspawn to hold a new brush".to_string());
                return Ok(None);
            }
        },
        Some(typed) => {
            let Some(object) = session.select_option("--into", typed)? else {
                return Ok(None);
            };
            if let Some(region) = session.locks.own(&session.index, object) {
                let problem = format!(
                    "{} belongs to locked region `{region}`; no flag adds a brush to a locked \
                     region's own entities",
                    session.describe(object)
                );
                session.problems.push(problem);
                return Ok(None);
            }
            let view = &session.index.view;
            let source = match object {
                ObjectId::Group(group) => Some(view.groups[group].source),
                ObjectId::Layer(layer) => view.layers[layer].source.or(view.worldspawn),
                ObjectId::Worldspawn => view.worldspawn,
                ObjectId::Entity(entity) if view.entities[entity].is_brush_entity() => {
                    Some(view.entities[entity].source)
                }
                ObjectId::Region(region) => match session.index.meta.regions[region].entities[..] {
                    [entity] => Some(view.entities[entity].source),
                    _ => None,
                },
                _ => None,
            };
            match source {
                Some(source) => source,
                None => {
                    let problem = format!(
                        "--into takes a group, a layer or a brush entity; {} is none of them",
                        session.describe(object)
                    );
                    session.problems.push(problem);
                    return Ok(None);
                }
            }
        }
    };
    Ok(Some(Container {
        entity: session.run.before.entities[source].id,
        source,
    }))
}

/// Add `solid` to `container`, and to its copy in every other instance of
/// a link it sits inside, each moved by that instance's exact translation.
fn add(
    session: &mut Session<'_>,
    container: Container,
    solid: &Solid,
    textures: &Textures,
    dialect: Dialect,
    grid: &Option<Q>,
) {
    let mut targets = vec![(container.entity, solid.clone(), None)];
    if let Some(place) = session.links.place(container.source) {
        let document = session.index.view.document;
        match session.links.exact_counterparts(document, place) {
            Ok(copies) => {
                for copy in copies {
                    let group = session.links.instance_group(super::linked::Place {
                        instance: copy.instance,
                        ..place
                    });
                    targets.push((
                        session.run.before.entities[copy.entity].id,
                        solid.translated(&copy.by),
                        Some(group),
                    ));
                }
            }
            Err(reason) => {
                session.problems.push(reason);
                return;
            }
        }
    }
    for (entity, solid, instance) in targets {
        let descriptor = bounds_text(&solid);
        let descriptor = match instance {
            Some(group) => format!(
                "the new {descriptor} in linked instance {}",
                session.describe(ObjectId::Group(group))
            ),
            None => format!("the new {descriptor}"),
        };
        if let Some(vertex) = off_grid(&solid, grid) {
            session
                .problems
                .push(off_grid_problem(&descriptor, &vertex, grid));
            continue;
        }
        let written = faces(&solid, &[], |plane, points| {
            new_surface(textures.for_plane(plane), dialect, points)
        });
        let written = match written {
            Ok(written) => written,
            Err(unprintable) => {
                session.problems.push(format!(
                    "{descriptor}: its face on plane {} needs vertex {}, which no number in a \
                     map states exactly; use a --grid its vertices lie on",
                    plane_text(&unprintable.plane),
                    super::exact_args::point_text(&unprintable.vertex)
                ));
                continue;
            }
        };
        if let Some(shape) = shape_of_faces(&written) {
            for hit in session.locks.solid(&shape) {
                if session.common.force_lock {
                    session
                        .notes
                        .notes
                        .push(format!("{descriptor}: added inside {hit} (--force-lock)"));
                } else {
                    session.problems.push(format!(
                        "{descriptor} would lie in {hit}; pass --force-lock only when the author \
                         asks for it"
                    ));
                }
            }
        }
        if let Err(reason) = session.run.add_brush(entity, written, solid) {
            session.problems.push(reason);
        }
    }
}

pub(super) fn off_grid_problem(descriptor: &str, vertex: &str, grid: &Option<Q>) -> String {
    let step = grid
        .as_ref()
        .and_then(crate::map::exact::printed)
        .unwrap_or_default();
    format!(
        "{descriptor}: vertex {vertex} lies off grid {step}; pass a finer --grid, or --grid none"
    )
}

/// A plane as its outward normal, rounded as a face descriptor prints it.
pub(super) fn plane_text(plane: &Plane) -> String {
    let normal = plane.unit_normal();
    let f = |value: f64| {
        let rounded = (value * 10_000.0).round() / 10_000.0;
        crate::map::style::number(rounded + 0.0)
    };
    format!("({},{},{})", f(normal.x), f(normal.y), f(normal.z))
}
