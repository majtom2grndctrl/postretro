//! `push`: move faces along their normals. An axial face takes a distance,
//! negative inward; any face takes `--by x,y,z`, which translates its plane.
//! The pushed face's points move along one axis, the largest of its normal,
//! by exactly the plane's move along it, unsnapped; its texture fields follow
//! `move`'s texture lock for the move along its normal. Each other face keeps
//! its line, and one the push leaves with no part of the brush is dropped and
//! noted. In a linked copy the pushed face takes the selected brush's pushed
//! face carried into the copy's frame.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use glam::DVec3;
use num_traits::{Signed, ToPrimitive, Zero};

use super::{Held, copies, line_on, made_off_grid, planed, push_once, sound, write};
use crate::map::document::{Face, Node, NodeId};
use crate::map::edit::transform::locked_surface;
use crate::map::edit::uv;
use crate::map::exact::{ExactMotion, Plane, Point, Q, Solid, as_printed, face_points};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::edit::brush::{off_grid_problem, plane_text};
use crate::map::verbs::edit::exact_args::{grid, number, point};
use crate::map::verbs::edit::face_carry::{BrushIndex, differed, differing};
use crate::map::verbs::edit::faces::HeldFace;
use crate::map::verbs::edit::linked_exact::Carried;
use crate::map::verbs::edit::{Seams, Session, open, path_and_rest};
use crate::map::verbs::refusal::{Refusal, usage};
use crate::map::view::ObjectId;

/// How far each face goes.
enum By {
    /// Along an axial face's outward normal.
    Distance(Q),
    /// The face's plane translated by this vector.
    Vector(Point),
}

/// One face to push: its brush, its plane as read, the face as the run
/// names it, and the vector its plane moves by.
struct Push {
    held: Held,
    plane: Plane,
    face: ObjectId,
    by: Point,
    /// On a linked copy that, as read, drew its texture or held its flags
    /// otherwise than the selected face carried there: the note that it now
    /// takes the carried face.
    differed: Option<String>,
}

pub(in crate::map::verbs::edit) fn push(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let (path, mut terms) = path_and_rest(args, "push")?;
    let by = match args.value("--by") {
        Some(typed) => By::Vector(point("push", typed)?),
        None => {
            // A lone term is a selection with no distance.
            if terms.len() < 2 {
                return Err(usage(
                    "push needs a distance or --by x,y,z after its face selection",
                ));
            }
            let typed = terms.pop().expect("two terms");
            By::Distance(number("push", &typed)?)
        }
    };
    if terms.is_empty() {
        return Err(usage(
            "push needs a face selection and a distance, or --by x,y,z",
        ));
    }
    let grid = grid("push", args.value("--grid"))?;
    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    let selected = session.select(&terms, args.all)?;

    let pushes = plan(&mut session, &selected, &by, &sizes);
    // Each brush once, its faces in selection order.
    let mut brushes: Vec<Held> = Vec::new();
    for push in &pushes {
        if !brushes.contains(&push.held) {
            brushes.push(push.held);
        }
    }
    // Of a link's instances, the first brush leads: each copy's pushed faces
    // take its pushed faces, carried.
    let mut leads: HashMap<NodeId, (NodeId, ExactMotion)> = HashMap::new();
    let mut written: HashMap<NodeId, Vec<Face>> = HashMap::new();
    for held in brushes {
        let faces: Vec<&Push> = pushes.iter().filter(|push| push.held == held).collect();
        let carried = leads
            .get(&held.id)
            .and_then(|(lead, motion)| Some(Carried::new(written.get(lead)?.clone(), motion)));
        let Some(lines) = reshape(&mut session, held, &faces, carried.as_ref(), &grid, &sizes)
        else {
            continue;
        };
        // A link that does not carry has refused the run in `plan`.
        if !leads.contains_key(&held.id)
            && let Ok(found) = copies(&session, held)
        {
            for (copy, motion) in found {
                leads.insert(copy.id, (held.id, motion));
            }
        }
        written.insert(held.id, lines);
    }
    session.finish(seams)
}

/// Every face the selection names, then its copy in each other instance of
/// a link, each once.
fn plan(
    session: &mut Session<'_>,
    selected: &[ObjectId],
    by: &By,
    sizes: &TextureSizes,
) -> Vec<Push> {
    let mut index = BrushIndex::default();
    let mut pushes: Vec<Push> = Vec::new();
    for &object in selected {
        let ObjectId::Face(face) = object else {
            let problem = format!(
                "{} is not a face; push takes faces, such as brush[x,y,z..x,y,z]:+z",
                session.describe(object)
            );
            session.problems.push(problem);
            continue;
        };
        let held_face = &session.index.view.faces[face];
        let (brush, line) = (held_face.brush, held_face.line);
        let held = Held::of_view(session, brush);
        let Some(plane) = face_points(&held.brush(session).faces[line])
            .and_then(|points| Plane::from_points(&points))
        else {
            let problem = format!(
                "{} has no plane: its three points are in one line",
                session.describe(object)
            );
            session.problems.push(problem);
            continue;
        };
        let vector = match by {
            By::Vector(vector) => vector.clone(),
            By::Distance(distance) => match plane.axis() {
                Some(axis) => {
                    let mut vector = Point([Q::zero(), Q::zero(), Q::zero()]);
                    vector.0[axis] = if plane.normal[axis].is_positive() {
                        distance.clone()
                    } else {
                        -distance
                    };
                    vector
                }
                None => {
                    let problem = format!(
                        "{} is not axial; give it --by x,y,z, which moves its plane by that \
                         vector",
                        session.describe(object)
                    );
                    session.problems.push(problem);
                    continue;
                }
            },
        };
        let found = match copies(session, held) {
            Ok(found) => found,
            Err(reason) => {
                // Every selected face of the link reports the same reason.
                push_once(session, reason);
                continue;
            }
        };
        let mut add = |push: Push| {
            if !pushes
                .iter()
                .any(|held| held.held == push.held && held.plane == push.plane)
            {
                pushes.push(push);
            }
        };
        add(Push {
            held,
            plane: plane.clone(),
            face: object,
            by: vector.clone(),
            differed: None,
        });
        let notes = differences(
            session,
            &mut index,
            HeldFace::at(&session.index, face),
            sizes,
        );
        for ((copy, motion), differed) in found.into_iter().zip(notes) {
            let moved = plane.moved(&motion);
            let Some(line) = line_on(copy.brush(session), &moved) else {
                let problem = format!(
                    "{}'s copy {} has no face on its plane",
                    session.describe(object),
                    session.describe(copy.object)
                );
                session.problems.push(problem);
                continue;
            };
            add(Push {
                held: copy,
                plane: moved,
                face: face_object(session, copy, line),
                by: motion.vector(&vector),
                differed,
            });
        }
    }
    pushes
}

/// For each linked copy of `face`, in instance order, the note that it drew
/// differently as read, when it did.
fn differences(
    session: &Session<'_>,
    index: &mut BrushIndex,
    face: HeldFace,
    sizes: &TextureSizes,
) -> Vec<Option<String>> {
    let Some(place) = session.links.place(face.entity) else {
        return Vec::new();
    };
    let document = session.index.view.document;
    let at = session.index.view.brushes[face.brush].source.1;
    let Ok(copies) = session
        .links
        .face_counterparts(document, place, at, face.line)
    else {
        return Vec::new();
    };
    differing(&session.index, index, face, &copies, sizes)
        .into_iter()
        .zip(&copies)
        .map(|(difference, copy)| {
            let copy = index.held_face(&session.index, copy);
            Some(differed(session, copy.face, face.face, difference?))
        })
        .collect()
}

/// Face line `line` of `held` as the run names it.
fn face_object(session: &Session<'_>, held: Held, line: usize) -> ObjectId {
    let view = &session.index.view;
    let ObjectId::Brush(brush) = held.object else {
        return held.object;
    };
    view.brushes[brush]
        .faces
        .clone()
        .find(|&face| view.faces[face].line == line)
        .map_or(held.object, ObjectId::Face)
}

/// Push `faces` of `held` in order, each reading what the last left, and
/// write the brush once. `carried` holds the lead brush's lines after its
/// own push, for a linked copy. Returns the brush's lines, or `None` when it
/// refuses.
fn reshape(
    session: &mut Session<'_>,
    held: Held,
    faces: &[&Push],
    carried: Option<&Carried>,
    grid: &Option<Q>,
    sizes: &TextureSizes,
) -> Option<Vec<Face>> {
    let first = sound(session, held)?;
    let source = held.brush(session).clone();
    let mut current = planed(&source);
    let mut solid = first.clone();
    for push in faces {
        let face = session.describe(push.face);
        let Some(at) = current.iter().position(|(plane, _)| plane == &push.plane) else {
            session.problems.push(format!(
                "{face}: an earlier push in this run erased this face; push it in a run of its own"
            ));
            return None;
        };
        let moved = push.plane.translated(&push.by);
        if moved == push.plane {
            let note = if push.by.0.iter().all(Zero::is_zero) {
                format!("{face}: the distance is zero; its plane stays")
            } else {
                format!("{face}: --by runs along the face; its plane stays")
            };
            session.notes.notes.push(note);
            continue;
        }
        let Some(line) = pushed_line(&current, at, &push.plane, &push.by, sizes) else {
            session.problems.push(format!(
                "{face}: a pushed point needs more digits than a map number states"
            ));
            return None;
        };
        // Texture lock wraps the pushed face's offsets by its texture's
        // size, by one texel when it cannot find it, as `move` warns.
        let pushed = &current[at].1.surface;
        if uv::wraps(pushed)
            && let Some(warning) = sizes.lookup(&pushed.texture).wrap_warning(&pushed.texture)
        {
            session.notes.warn_once(warning);
        }
        let mut planes: Vec<Plane> = current.iter().map(|(plane, _)| plane.clone()).collect();
        planes[at] = moved.clone();
        let next = match Solid::trimmed(planes) {
            Ok(next) if next.planes.contains(&moved) => next,
            Ok(_) => {
                session.problems.push(format!(
                    "{face}: the push carries the face past the brush's other faces, leaving it \
                     no part of {}",
                    session.describe(held.object)
                ));
                return None;
            }
            Err(_) => {
                session.problems.push(format!(
                    "{face}: the push reaches or passes the brush's opposite side; to delete \
                     the brush, use remove"
                ));
                return None;
            }
        };
        let mut line = line;
        if let Some(surface) =
            carried.and_then(|carried| carried.surface(&moved, &line.points, sizes))
        {
            line.surface = surface;
        }
        if let Some(note) = &push.differed {
            session.notes.notes.push(note.clone());
        }
        current[at] = (moved, line);
        let mut kept = Vec::with_capacity(current.len());
        for (plane, line) in current {
            if next.planes.contains(&plane) {
                kept.push((plane, line));
            } else {
                let erased = match line.source.text {
                    Some(_) => source
                        .faces
                        .iter()
                        .position(|held| held.source == line.source)
                        .map(|at| session.describe(face_object(session, held, at))),
                    None => None,
                };
                let erased = erased.unwrap_or_else(|| format!("its face {}", plane_text(&plane)));
                session.notes.notes.push(format!(
                    "{}: pushing {face} erased {erased}",
                    session.describe(held.object)
                ));
            }
        }
        current = kept;
        solid = next;
    }
    if let Some(vertex) = made_off_grid(&first, &solid, grid) {
        let problem = off_grid_problem(&session.describe(held.object), &vertex, grid);
        session.problems.push(problem);
        return None;
    }
    let lines = current.iter().map(|(_, line)| line.clone()).collect();
    if solid.same_as(&first) {
        return Some(lines);
    }
    // `current` holds every plane of the trimmed solid, so `write` never asks
    // for a face it lacks and the fallback is not reached; `current` is
    // non-empty because `sound` accepted a solid, which has planes.
    let fallback = current[0].1.surface.clone();
    write(session, held, solid, &current, &[], |_, _| fallback.clone()).then_some(lines)
}

/// Face `at` of `current` moved with its plane by `by`: its points along the
/// largest axis of its normal by exactly the plane's move along it, its
/// texture fields as `move` writes them for the move along its normal.
/// `None` when a moved point is one no map number states.
fn pushed_line(
    current: &[(Plane, Face)],
    at: usize,
    plane: &Plane,
    by: &Point,
    sizes: &TextureSizes,
) -> Option<Face> {
    let face = &current[at].1;
    let normal = plane.normal_point();
    let rise = normal.dot(by);
    // The largest component of the normal, ties going x, then y, then z.
    let mut axis = 0;
    for other in 1..3 {
        if normal.0[other].abs() > normal.0[axis].abs() {
            axis = other;
        }
    }
    let step = &rise / &normal.0[axis];
    let mut points = [DVec3::ZERO; 3];
    for (point, exact) in points.iter_mut().zip(face_points(face)?) {
        let mut moved = exact;
        moved.0[axis] = &moved.0[axis] + &step;
        *point = as_printed(&moved)?;
    }
    // The move along the unit normal, as `move` would make it.
    let length = normal
        .0
        .iter()
        .map(|value| value.to_f64().unwrap_or(0.0).powi(2))
        .sum::<f64>()
        .sqrt();
    let delta = plane.unit_normal() * (rise.to_f64().unwrap_or(0.0) / length);
    let faces: Vec<Face> = current.iter().map(|(_, face)| face.clone()).collect();
    let surface = locked_surface(&faces, at, delta, sizes.size(&face.surface.texture));
    Some(Face {
        points,
        surface,
        source: Node {
            lead: face.source.lead.clone(),
            text: None,
        },
    })
}
