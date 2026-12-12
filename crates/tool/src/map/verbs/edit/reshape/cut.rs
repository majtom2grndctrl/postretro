//! `clip`, `carve` and `intersect`: cut each selected brush by a plane or a
//! cutter, exactly. A clip keeps one side of a plane or both; a carve takes
//! the cutter's volume out of each brush, splitting by the cutter's planes
//! in a fixed order (axial first, x then y then z, low before high; then
//! oblique, in the cutter's line order); an intersect keeps each brush's
//! overlap with the cutter. A brush cutter goes in the same run. What a cut
//! leaves stays where its source stood; a split's pieces name their source.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::BTreeMap;

use glam::DVec3;
use num_traits::{Signed, ToPrimitive, Zero};

use super::{Held, copies, lines, made_off_grid, off_grid, planed, sound, write};
use crate::map::document::{Brush, Face, NodeId};
use crate::map::exact::{
    Dialect, Plane, Point, Q, Side, Solid, as_printed, face_points, new_surface,
};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::edit::exact_args::{
    box_solid, corners, grid, number, point, texture_warning, unwritable_texture,
};
use crate::map::verbs::edit::remove::outermost;
use crate::map::verbs::edit::{Seams, Session, open, path_and_rest};
use crate::map::verbs::{Refusal, usage};
use crate::map::view::{ObjectId, Owner};

/// Which side of a clip plane stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Keep {
    Front,
    Back,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verb {
    Clip(Keep),
    Carve,
    Intersect,
}

impl Verb {
    fn name(self) -> &'static str {
        match self {
            Self::Clip(_) => "clip",
            Self::Carve => "carve",
            Self::Intersect => "intersect",
        }
    }
}

/// A plane that cuts, three points on it wound for it, and, on a brush
/// cutter, the texture of the cutter face on it.
#[derive(Debug, Clone)]
struct Blade {
    plane: Plane,
    points: [Point; 3],
    texture: Option<String>,
}

impl Blade {
    fn translated(&self, by: &Point) -> Self {
        Self {
            plane: self.plane.translated(by),
            points: self.points.clone().map(|point| point.add(by)),
            texture: self.texture.clone(),
        }
    }
}

/// What cuts: a clip's plane, or a cutter with its blades in cut order.
#[derive(Debug, Clone)]
enum Tool {
    Plane(Box<Blade>),
    Cutter { solid: Solid, blades: Vec<Blade> },
}

impl Tool {
    fn translated(&self, by: &Point) -> Self {
        match self {
            Self::Plane(blade) => Self::Plane(Box::new(blade.translated(by))),
            Self::Cutter { solid, blades } => Self::Cutter {
                solid: solid.translated(by),
                blades: blades.iter().map(|blade| blade.translated(by)).collect(),
            },
        }
    }

    fn blades(&self) -> &[Blade] {
        match self {
            Self::Plane(blade) => std::slice::from_ref(&**blade),
            Self::Cutter { blades, .. } => blades,
        }
    }
}

/// How the run was told what cuts, before the map is read.
enum Typed {
    Plane(Box<Blade>),
    Box(Box<(Point, Point)>),
    Brush(String),
}

pub(in crate::map::verbs::edit) fn clip(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let keep = match args.value("--keep") {
        None | Some("both") => Keep::Both,
        Some("front") => Keep::Front,
        Some("back") => Keep::Back,
        Some(other) => {
            return Err(usage(format!(
                "clip: --keep takes front, back or both, not `{other}`"
            )));
        }
    };
    run(Verb::Clip(keep), args, seams)
}

pub(in crate::map::verbs::edit) fn carve(
    args: &Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    run(Verb::Carve, args, seams)
}

pub(in crate::map::verbs::edit) fn intersect(
    args: &Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    run(Verb::Intersect, args, seams)
}

fn run(verb: Verb, args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let name = verb.name();
    let (path, mut terms) = path_and_rest(args, name)?;
    let typed = match verb {
        Verb::Clip(_) => Typed::Plane(Box::new(clip_plane(&mut terms)?)),
        Verb::Carve | Verb::Intersect => {
            let boxed = terms.last().and_then(|word| corners(name, word).ok());
            match (boxed, args.value("--cutter")) {
                (Some(_), Some(_)) => {
                    return Err(usage(format!(
                        "{name} takes a box cutter or --cutter, not both"
                    )));
                }
                (Some((low, high)), None) => {
                    terms.pop();
                    Typed::Box(Box::new((low, high)))
                }
                (None, Some(cutter)) => Typed::Brush(cutter.to_string()),
                (None, None) => {
                    return Err(usage(format!(
                        "{name} needs a cutter: a box x,y,z..x,y,z last, or --cutter <brush>"
                    )));
                }
            }
        }
    };
    if terms.is_empty() {
        return Err(usage(format!("{name} needs a brush selection")));
    }
    let grid = grid(name, args.value("--grid"))?;
    let texture = args.value("--texture").map(str::to_string);
    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    if let Some(texture) = &texture {
        if let Some(reason) = unwritable_texture(texture) {
            session.problems.push(reason);
        } else if let Some(warning) = texture_warning(&sizes, texture) {
            session.notes.warnings.push(warning);
        }
    }
    let selected = session.select(&terms, args.all)?;
    let brushes = brushes_of(&mut session, &selected);

    // The cutter, and the brushes it takes with it.
    let (tool, cutter) = match typed {
        Typed::Plane(blade) => (Some(Tool::Plane(blade)), None),
        Typed::Box(corners) => match box_solid(&corners.0, &corners.1) {
            Ok(solid) => {
                let blades = box_blades(&solid);
                (Some(Tool::Cutter { solid, blades }), None)
            }
            Err(axis) => {
                session
                    .problems
                    .push(format!("the cutter box is flat on {axis}; it cuts nothing"));
                (None, None)
            }
        },
        Typed::Brush(descriptor) => brush_cutter(&mut session, &descriptor),
    };

    // Each selected brush, then its copy in every other instance of a link,
    // moved there by that instance's translation.
    let mut work: Vec<(Held, Option<Point>)> = brushes.iter().map(|&held| (held, None)).collect();
    for &held in &brushes {
        match copies(&session, held) {
            Ok(found) => {
                for (copy, by) in found {
                    if brushes.contains(&copy) {
                        let problem = format!(
                            "the selection holds {} and its copy {} in another instance of `{}`; \
                             select the brush in one instance, and the cut lands in each",
                            session.describe(held.object),
                            session.describe(copy.object),
                            link_of(&session, held)
                        );
                        if !session.problems.contains(&problem) {
                            session.problems.push(problem);
                        }
                    } else if !work.iter().any(|(done, _)| *done == copy) {
                        work.push((copy, Some(by)));
                    }
                }
            }
            Err(reason) => session.problems.push(reason),
        }
    }
    if let Some(cutter) = &cutter {
        check_cutter(&mut session, cutter, &work);
    }
    let Some(tool) = tool else {
        return session.finish(seams);
    };

    for (held, by) in work {
        let tool = match &by {
            Some(by) => tool.translated(by),
            None => tool.clone(),
        };
        cut(&mut session, verb, held, &tool, &grid, texture.as_deref());
    }
    if let Some(cutter) = cutter {
        for held in cutter.removed {
            session.lock(held.object);
            if let Err(reason) = session.run.remove_brush(held.id) {
                session.problems.push(reason);
            }
        }
    }
    session.finish(seams)
}

/// A clip's plane, the last word `x=<n>` (or `y`, `z`) or the last three
/// words, points. Front is the side the axis grows toward, or the side the
/// three points wind clockwise from.
fn clip_plane(terms: &mut Vec<String>) -> Result<Blade, Refusal> {
    let missing = || {
        usage(
            "clip needs a brush selection and a plane: x=<n>, y=<n>, z=<n>, or three points x,y,z",
        )
    };
    let last = terms.last().ok_or_else(missing)?.clone();
    if let Some((axis, value)) = last.split_once('=')
        && let Some(axis) = ["x", "y", "z"].iter().position(|name| *name == axis)
    {
        let value = number("clip", value)?;
        terms.pop();
        return Ok(axial_blade(axis, &value));
    }
    if terms.len() >= 4 {
        let words = &terms[terms.len() - 3..];
        let points: Vec<Point> = words
            .iter()
            .filter_map(|word| point("clip", word).ok())
            .collect();
        if let Ok(points) = <[Point; 3]>::try_from(points) {
            let Some(plane) = Plane::from_points(&points) else {
                return Err(usage("clip: the three points lie in one line"));
            };
            terms.truncate(terms.len() - 3);
            return Ok(Blade {
                plane,
                points,
                texture: None,
            });
        }
    }
    Err(missing())
}

/// The plane `axis = value`, facing the axis's growth, through three points
/// one unit apart.
fn axial_blade(axis: usize, value: &Q) -> Blade {
    let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut origin = Point([Q::zero(), Q::zero(), Q::zero()]);
    origin.0[axis] = value.clone();
    let step = |along: usize| {
        let mut moved = origin.clone();
        moved.0[along] = Q::from_integer(1.into());
        moved
    };
    // (p2 − p0) × (p1 − p0) = e_b × e_c = e_axis.
    let points = [origin.clone(), step(c), step(b)];
    Blade {
        plane: Plane::axial(axis, value),
        points,
        texture: None,
    }
}

/// A box cutter's planes in cut order: x low, x high, y low, y high, z low,
/// z high, each through three of its corners.
fn box_blades(solid: &Solid) -> Vec<Blade> {
    let mut blades: Vec<Blade> = solid
        .planes
        .iter()
        .zip(&solid.faces)
        .map(|(plane, polygon)| Blade {
            plane: plane.clone(),
            points: polygon_points(polygon),
            texture: None,
        })
        .collect();
    blades.sort_by_key(|blade| axial_rank(&blade.plane));
    blades
}

/// Three vertices of a convex face, wound for its plane as a face line
/// states them; the typed corners of a box always print.
fn polygon_points(polygon: &[Point]) -> [Point; 3] {
    // Counter-clockwise seen from outside; a face line runs clockwise.
    [polygon[0].clone(), polygon[2].clone(), polygon[1].clone()]
}

/// Axial planes first, x then y then z, low before high; then the rest, in
/// their own order.
fn axial_rank(plane: &Plane) -> usize {
    match plane.axis() {
        Some(axis) => 2 * axis + usize::from(plane.normal[axis].is_positive()),
        None => 6,
    }
}

/// A `--cutter` brush: what cuts, read as written, and every brush the run
/// removes with it.
struct Cutter {
    held: Held,
    /// The cutter and its copies in the other instances of its link.
    removed: Vec<Held>,
}

fn brush_cutter(session: &mut Session<'_>, typed: &str) -> (Option<Tool>, Option<Cutter>) {
    let Ok(Some(object)) = session.select_option("--cutter", typed) else {
        return (None, None);
    };
    let ObjectId::Brush(brush) = object else {
        let problem = format!("--cutter names {}, not one brush", session.describe(object));
        session.problems.push(problem);
        return (None, None);
    };
    let held = Held::of_view(session, brush);
    let Some(solid) = sound(session, held) else {
        return (None, None);
    };
    let mut blades: Vec<Blade> = planed(held.brush(session))
        .into_iter()
        .filter_map(|(plane, face)| {
            Some(Blade {
                points: face_points(&face)?,
                texture: Some(face.surface.texture.clone()),
                plane,
            })
        })
        .collect();
    // Stable: oblique planes keep their line order.
    blades.sort_by_key(|blade| axial_rank(&blade.plane));
    let mut removed = vec![held];
    match copies(session, held) {
        Ok(found) => removed.extend(found.into_iter().map(|(copy, _)| copy)),
        Err(reason) => session.problems.push(reason),
    }
    (
        Some(Tool::Cutter { solid, blades }),
        Some(Cutter { held, removed }),
    )
}

/// A cutter must not be cut, and must leave no brush entity empty.
fn check_cutter(session: &mut Session<'_>, cutter: &Cutter, work: &[(Held, Option<Point>)]) {
    for (held, by) in work {
        if !cutter.removed.contains(held) {
            continue;
        }
        let problem = match by {
            None if *held == cutter.held => format!(
                "the --cutter {} is also selected; a cutter cuts the selection and goes",
                session.describe(cutter.held.object)
            ),
            _ => format!(
                "the --cutter {} is also selected: {} is its copy in another instance of `{}`",
                session.describe(cutter.held.object),
                session.describe(held.object),
                link_of(session, cutter.held)
            ),
        };
        session.problems.push(problem);
        return;
    }
    let view = &session.index.view;
    for held in &cutter.removed {
        let entity = view
            .entities
            .iter()
            .position(|entity| entity.source == held.entity);
        if let Some(entity) = entity
            && view.entities[entity].is_brush_entity()
            && view.entities[entity].brushes.len() == 1
        {
            let problem = format!(
                "removing the --cutter {} leaves {} with no brush; remove the entity instead, \
                 or cut with a box",
                session.describe(held.object),
                session.describe(ObjectId::Entity(entity))
            );
            session.problems.push(problem);
        }
    }
}

/// `link:<id>` for the link `held` sits inside.
fn link_of(session: &Session<'_>, held: Held) -> String {
    session
        .links
        .place(held.entity)
        .map(|place| format!("link:{}", session.links.links[place.link].id))
        .unwrap_or_default()
}

/// The brushes the selection stands for: a brush itself, a brush entity's
/// brushes, every brush in a group at any depth, a region's brush entities'
/// brushes. Each once, in selection order.
fn brushes_of(session: &mut Session<'_>, selected: &[ObjectId]) -> Vec<Held> {
    let objects = outermost(&session.index, selected);
    let mut found: Vec<usize> = Vec::new();
    for object in objects {
        let index = &session.index;
        let view = &index.view;
        let entity_brushes = |entity: usize, found: &mut Vec<usize>| {
            found.extend(view.entities[entity].brushes.clone());
        };
        match object {
            ObjectId::Brush(brush) => found.push(brush),
            ObjectId::Entity(entity) if view.entities[entity].is_brush_entity() => {
                entity_brushes(entity, &mut found);
            }
            ObjectId::Region(region) => {
                for &entity in &index.meta.regions[region].entities {
                    entity_brushes(entity, &mut found);
                }
            }
            ObjectId::Group(group) => {
                for (brush, held) in view.brushes.iter().enumerate() {
                    let inside = match held.owner {
                        Owner::World => index.contains(group, ObjectId::Brush(brush)),
                        Owner::Entity(entity) => index.contains(group, ObjectId::Entity(entity)),
                    };
                    if inside {
                        found.push(brush);
                    }
                }
            }
            _ => {
                let problem = format!(
                    "{} holds no brush to cut; select brushes, or a group or brush entity \
                     holding them",
                    session.describe(object)
                );
                session.problems.push(problem);
            }
        }
    }
    let mut seen = Vec::new();
    found.retain(|brush| {
        let fresh = !seen.contains(brush);
        seen.push(*brush);
        fresh
    });
    found
        .into_iter()
        .map(|brush| Held::of_view(session, brush))
        .collect()
}

/// Cut one brush, writing what is left or refusing.
fn cut(
    session: &mut Session<'_>,
    verb: Verb,
    held: Held,
    tool: &Tool,
    grid: &Option<Q>,
    texture: Option<&str>,
) {
    let Some(source) = sound(session, held) else {
        return;
    };
    let descriptor = session.describe(held.object);
    let untouched = |session: &mut Session<'_>, why: &str| {
        session
            .notes
            .notes
            .push(format!("{descriptor}: {why}; untouched"));
    };
    let pieces: Vec<Solid> = match (verb, tool) {
        (Verb::Clip(keep), Tool::Plane(blade)) => {
            let empty = |side: &str| {
                format!(
                    "{descriptor} lies wholly on the {side} side of the plane, so keeping that \
                     side leaves nothing; to delete it, use remove"
                )
            };
            match (source.side(&blade.plane), keep) {
                (Side::Back, Keep::Front) => {
                    session
                        .problems
                        .push(empty("back").replace("on the back", "off the front"));
                    return;
                }
                (Side::Front, Keep::Back) => {
                    session
                        .problems
                        .push(empty("front").replace("on the front", "off the back"));
                    return;
                }
                (Side::Back | Side::Front, _) => {
                    untouched(session, "the plane does not cross it");
                    return;
                }
                (Side::Both, keep) => {
                    let (back, front) = source.split(&blade.plane);
                    match keep {
                        Keep::Back => back.into_iter().collect(),
                        Keep::Front => front.into_iter().collect(),
                        Keep::Both => back.into_iter().chain(front).collect(),
                    }
                }
            }
        }
        (
            Verb::Carve,
            Tool::Cutter {
                solid: cutter,
                blades,
            },
        ) => {
            let Some(overlap) = source.intersection(cutter) else {
                untouched(session, "the cutter does not overlap it with volume");
                return;
            };
            if source.within(cutter) {
                session.problems.push(format!(
                    "{descriptor} lies wholly inside the cutter; a carve would leave nothing. To \
                     delete it, use remove"
                ));
                return;
            }
            let mut pieces = Vec::new();
            let mut remaining = source.clone();
            for blade in blades {
                let (inside, outside) = remaining.split(&blade.plane);
                pieces.extend(outside);
                match inside {
                    Some(inside) => remaining = inside,
                    None => break,
                }
            }
            let expected = &source.volume - &overlap.volume;
            let kept = pieces
                .iter()
                .fold(Q::zero(), |sum, piece| sum + &piece.volume);
            if kept != expected {
                session.problems.push(format!(
                    "internal error: the carve of {descriptor} does not conserve volume; nothing \
                     written"
                ));
                return;
            }
            pieces
        }
        (Verb::Intersect, Tool::Cutter { solid: cutter, .. }) => {
            if source.within(cutter) {
                untouched(session, "it lies wholly inside the cutter");
                return;
            }
            match source.intersection(cutter) {
                Some(overlap) => vec![overlap],
                None => {
                    session.problems.push(format!(
                        "the cutter misses {descriptor} or only touches it, so the intersect \
                         would leave nothing; to delete it, use remove"
                    ));
                    return;
                }
            }
        }
        _ => unreachable!("each verb gets its own tool"),
    };
    for piece in &pieces {
        if let Some(vertex) = made_off_grid(&source, piece, grid) {
            let problem = off_grid(&descriptor, &vertex, grid);
            session.problems.push(problem);
            return;
        }
    }

    let brush = held.brush(session).clone();
    let kept = planed(&brush);
    let given = given(tool.blades());
    let dialect = dialect_of(&brush);
    let fallback = most_area(&brush, &source);
    let surface = |plane: &Plane, points: &[DVec3; 3]| {
        let name = texture
            .map(str::to_string)
            .or_else(|| {
                tool.blades()
                    .iter()
                    .find(|blade| &blade.plane.flipped() == plane || &blade.plane == plane)
                    .and_then(|blade| blade.texture.clone())
            })
            .unwrap_or_else(|| fallback.clone());
        new_surface(&name, dialect, points)
    };
    if let [piece] = &pieces[..] {
        write(session, held, piece.clone(), &kept, &given, surface);
        return;
    }
    session.lock(held.object);
    let mut written = Vec::with_capacity(pieces.len());
    for (number, piece) in pieces.iter().enumerate() {
        let label = format!("{descriptor} (piece {})", number + 1);
        let Some(faces) = lines(session, &label, piece, &kept, &given, surface) else {
            return;
        };
        written.push((faces, piece.clone()));
    }
    match session.run.split_brush(held.id, written) {
        Ok(ids) => {
            session.run.require_volume(
                ids.clone(),
                pieces
                    .iter()
                    .fold(Q::zero(), |sum, piece| sum + &piece.volume),
            );
            let source = session.index.descriptor(held.object).to_string();
            session
                .pieces
                .extend(ids.into_iter().map(|id: NodeId| (id, source.clone())));
        }
        Err(reason) => session.problems.push(format!("{descriptor}: {reason}")),
    }
}

/// Each blade's points as a new face on its plane, or on its plane turned
/// round, may state them.
fn given(blades: &[Blade]) -> Vec<(Plane, [DVec3; 3])> {
    let mut given = Vec::new();
    for blade in blades {
        let printed: Option<Vec<DVec3>> = blade.points.iter().map(as_printed).collect();
        let Some([a, b, c]) = printed.and_then(|points| <[DVec3; 3]>::try_from(points).ok()) else {
            continue;
        };
        given.push((blade.plane.clone(), [a, b, c]));
        given.push((blade.plane.flipped(), [a, c, b]));
    }
    given
}

/// The dialect most of `brush`'s faces use, Standard on a tie.
fn dialect_of(brush: &Brush) -> Dialect {
    let valve = brush
        .faces
        .iter()
        .filter(|face| face.surface.states_axes())
        .count();
    if 2 * valve > brush.faces.len() {
        Dialect::Valve
    } else {
        Dialect::Standard
    }
}

/// The texture covering most of `brush`'s face area, as the brush spells
/// it. Areas compare rounded to 1/1000 of a square unit; equal areas go to
/// the first name in byte order.
fn most_area(brush: &Brush, solid: &Solid) -> String {
    let mut areas: BTreeMap<&str, f64> = BTreeMap::new();
    for (plane, face) in planed(brush).iter().map(|(plane, face)| (plane, face)) {
        let Some(at) = solid.planes.iter().position(|held| held == plane) else {
            continue;
        };
        let polygon: Vec<DVec3> = solid.faces[at].iter().map(Point::approx).collect();
        let mut twice = DVec3::ZERO;
        for (i, &vertex) in polygon.iter().enumerate() {
            twice += vertex.cross(polygon[(i + 1) % polygon.len()]);
        }
        let texture = brush_texture(brush, face);
        *areas.entry(texture).or_default() += twice.length() / 2.0;
    }
    let mut best: Option<(&str, i64)> = None;
    for (name, area) in areas {
        let rounded = (area * 1000.0).round().to_i64().unwrap_or(i64::MAX);
        if best.is_none_or(|(_, most)| rounded > most) {
            best = Some((name, rounded));
        }
    }
    best.map_or_else(String::new, |(name, _)| name.to_string())
}

/// `face`'s texture as `brush` spells it.
fn brush_texture<'a>(brush: &'a Brush, face: &Face) -> &'a str {
    brush
        .faces
        .iter()
        .find(|held| held.source == face.source)
        .map_or("", |held| held.surface.texture.as_str())
}
