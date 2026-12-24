//! `clip`, `carve` and `intersect`: cut each selected brush by a plane or a
//! cutter, exactly. A clip keeps one side of a plane or both; a carve takes
//! the cutter's volume out of each brush, splitting by the cutter's planes
//! in a fixed order (axial first, x then y then z, low before high; then
//! oblique, in the cutter's line order); an intersect keeps each brush's
//! overlap with the cutter. A brush cutter is removed in the same run,
//! noted when it cut nothing.
//! What a cut leaves stays where its source stood; a split's pieces name
//! their source. In every other instance of a link the cut is the selected
//! one carried there: the tool moved, its planes in the selected brush's cut
//! order, so the pieces of each copy match the selected brush's one for one.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DVec3;
use num_traits::{Signed, Zero};

use super::cutter::{brush_cutter, brushes_of, link_of, remove_cutter, unselected};
use super::exposed::{Exposed, carried, given};
use super::{Held, copies, lines, made_off_grid, planed, push_once, sound, write};
use crate::map::document::NodeId;
use crate::map::exact::{ExactMotion, Plane, Point, Q, Side, Solid};
use crate::map::output::Output;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::verbs::args::Args;
use crate::map::verbs::edit::brush::off_grid_problem;
use crate::map::verbs::edit::exact_args::{
    box_solid, corners, grid, number, point, texture_warning, unwritable_texture,
};
use crate::map::verbs::edit::{Seams, Session, open, path_and_rest};
use crate::map::verbs::refusal::{Refusal, usage};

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
pub(super) struct Blade {
    pub(super) plane: Plane,
    pub(super) points: [Point; 3],
    pub(super) texture: Option<String>,
}

impl Blade {
    fn moved(&self, motion: &ExactMotion) -> Self {
        let mut points = self.points.each_ref().map(|point| motion.point(point));
        // A mirror turns the winding; swapped, the points state the moved
        // plane and not its back.
        if motion.mirrors() {
            points.swap(1, 2);
        }
        Self {
            plane: self.plane.moved(motion),
            points,
            texture: self.texture.clone(),
        }
    }
}

/// What cuts: a clip's plane, or a cutter with its blades in cut order.
#[derive(Debug, Clone)]
pub(super) enum Tool {
    Plane(Box<Blade>),
    Cutter { solid: Solid, blades: Vec<Blade> },
}

impl Tool {
    /// The tool `motion` carries this one onto, its blades still in this
    /// one's cut order.
    fn moved(&self, motion: &ExactMotion) -> Self {
        match self {
            Self::Plane(blade) => Self::Plane(Box::new(blade.moved(motion))),
            Self::Cutter { solid, blades } => Self::Cutter {
                solid: solid.moved(motion),
                blades: blades.iter().map(|blade| blade.moved(motion)).collect(),
            },
        }
    }

    pub(super) fn blades(&self) -> &[Blade] {
        match self {
            Self::Plane(blade) => std::slice::from_ref(&**blade),
            Self::Cutter { blades, .. } => blades,
        }
    }
}

/// A brush to cut, and for a linked copy, the selected brush it copies and
/// the motion onto it.
pub(super) type Work = (Held, Option<(Held, ExactMotion)>);

/// What every brush of one run is cut with.
struct Job<'a> {
    verb: Verb,
    /// As the selected brushes take it.
    tool: &'a Tool,
    grid: &'a Option<Q>,
    texture: Option<&'a str>,
    sizes: &'a TextureSizes,
}

/// How the run was told what cuts, before the map is read.
enum Typed {
    Plane(Box<Blade>),
    Corners(Box<(Point, Point)>),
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
            let boxed = match terms.last() {
                Some(word) if numeric(word) && word.contains("..") => Some(corners(name, word)?),
                _ => None,
            };
            match (boxed, args.value("--cutter")) {
                (Some(_), Some(_)) => {
                    return Err(usage(format!(
                        "{name} takes a box cutter or --cutter, not both"
                    )));
                }
                (Some((low, high)), None) => {
                    terms.pop();
                    Typed::Corners(Box::new((low, high)))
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
    if let Some(texture) = &texture {
        unwritable_texture(name, texture)?;
    }
    let opening = open(&path)?;
    let sizes = TextureSizes::for_map(std::path::Path::new(&path));
    let mut session = Session::new(&opening, args);
    if let Some(texture) = &texture
        && let Some(warning) = texture_warning(&sizes, texture)
    {
        session.notes.warnings.push(warning);
    }
    let selected = session.select(&terms, args.all)?;
    let brushes = brushes_of(&mut session, &selected);

    // The cutter, and the brushes it takes with it.
    let (tool, cutter) = match typed {
        Typed::Plane(blade) => (Some(Tool::Plane(blade)), None),
        Typed::Corners(typed) => match box_solid(&typed.0, &typed.1) {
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
        Typed::Brush(descriptor) => match brush_cutter(&mut session, &descriptor)? {
            Some((tool, cutter)) => (Some(tool), Some(cutter)),
            None => (None, None),
        },
    };

    // Each selected brush, then its copy in every other instance of a link.
    let mut work: Vec<Work> = brushes.iter().map(|&held| (held, None)).collect();
    for &held in &brushes {
        match copies(&session, held) {
            Ok(found) => {
                for (copy, motion) in found {
                    if brushes.contains(&copy) {
                        let problem = format!(
                            "the selection holds {} and its copy {} in another instance of `{}`; \
                             select the brush in one instance, and the cut lands in each",
                            session.describe(held.object),
                            session.describe(copy.object),
                            link_of(&session, held)
                        );
                        push_once(&mut session, problem);
                    } else if !work.iter().any(|(done, _)| *done == copy) {
                        work.push((copy, Some((held, motion))));
                    }
                }
            }
            Err(reason) => push_once(&mut session, reason),
        }
    }
    let clear = cutter
        .as_ref()
        .is_none_or(|cutter| unselected(&mut session, cutter, &work));
    let Some(tool) = tool else {
        return session.finish(seams);
    };

    let job = Job {
        verb,
        tool: &tool,
        grid: &grid,
        texture: texture.as_deref(),
        sizes: &sizes,
    };
    let mut changed = false;
    for (held, from) in work {
        // A selected cutter has refused the run; cutting it with itself
        // would only add a second, misleading refusal.
        if cutter
            .as_ref()
            .is_some_and(|cutter| cutter.removed.contains(&held))
        {
            continue;
        }
        changed |= cut(&mut session, &job, held, from.as_ref());
    }
    if let Some(cutter) = &cutter
        && clear
    {
        remove_cutter(&mut session, cutter, changed);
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
        let mut points = Vec::new();
        for word in words
            .iter()
            .filter(|word| numeric(word) && word.contains(','))
        {
            points.push(point("clip", word)?);
        }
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

/// Whether `word` starts as a typed number does, so reads as coordinates
/// and not as a selection term, which starts with a name.
fn numeric(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'))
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
pub(super) fn axial_rank(plane: &Plane) -> usize {
    match plane.axis() {
        Some(axis) => 2 * axis + usize::from(plane.normal[axis].is_positive()),
        None => 6,
    }
}

/// Cut one brush, writing what is left or refusing. A linked copy, `from`
/// the selected brush by a motion, is cut by the tool moved there. `true` when
/// the cut changes it.
fn cut(
    session: &mut Session<'_>,
    job: &Job<'_>,
    held: Held,
    from: Option<&(Held, ExactMotion)>,
) -> bool {
    let Some(source) = sound(session, held) else {
        return false;
    };
    let moved;
    let tool = match from {
        Some((_, motion)) => {
            moved = job.tool.moved(motion);
            &moved
        }
        None => job.tool,
    };
    let descriptor = session.describe(held.object);
    let untouched = |session: &mut Session<'_>, why: &str| {
        session
            .notes
            .notes
            .push(format!("{descriptor}: {why}; untouched"));
    };
    // What is left, and the volume the verify holds it to, worked out from
    // the source: a clip's is the source less any side dropped, a carve's
    // the source less the overlap, an intersect's the overlap.
    let (pieces, volume): (Vec<Solid>, Q) = match (job.verb, tool) {
        (Verb::Clip(keep), Tool::Plane(blade)) => {
            let empty = |place: &str| {
                format!(
                    "{descriptor} lies wholly {place} of the plane, so keeping that side leaves \
                     nothing; to delete it, use remove"
                )
            };
            match (source.side(&blade.plane), keep) {
                (Side::Back, Keep::Front) => {
                    session.problems.push(empty("off the front side"));
                    return false;
                }
                (Side::Front, Keep::Back) => {
                    session.problems.push(empty("off the back side"));
                    return false;
                }
                (Side::Back | Side::Front, _) => {
                    untouched(session, "the plane does not cross it");
                    return false;
                }
                (Side::Both, keep) => {
                    let (Some(back), Some(front)) = source.split(&blade.plane) else {
                        session.problems.push(format!(
                            "internal error: the plane crosses {descriptor} but leaves nothing \
                             on one side; nothing written"
                        ));
                        return false;
                    };
                    match keep {
                        Keep::Back => {
                            let volume = &source.volume - &front.volume;
                            (vec![back], volume)
                        }
                        Keep::Front => {
                            let volume = &source.volume - &back.volume;
                            (vec![front], volume)
                        }
                        Keep::Both => (vec![back, front], source.volume.clone()),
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
                return false;
            };
            if source.within(cutter) {
                session.problems.push(format!(
                    "{descriptor} lies wholly inside the cutter; a carve would leave nothing. To \
                     delete it, use remove"
                ));
                return false;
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
                return false;
            }
            (pieces, expected)
        }
        (Verb::Intersect, Tool::Cutter { solid: cutter, .. }) => {
            if source.within(cutter) {
                untouched(session, "it lies wholly inside the cutter");
                return false;
            }
            match source.intersection(cutter) {
                Some(overlap) => {
                    let volume = overlap.volume.clone();
                    (vec![overlap], volume)
                }
                None => {
                    session.problems.push(format!(
                        "the cutter misses {descriptor} or only touches it, so the intersect \
                         would leave nothing; to delete it, use remove"
                    ));
                    return false;
                }
            }
        }
        _ => unreachable!("each verb gets its own tool"),
    };
    for piece in &pieces {
        if let Some(vertex) = made_off_grid(&source, piece, job.grid) {
            let problem = off_grid_problem(&descriptor, &vertex, job.grid);
            session.problems.push(problem);
            return false;
        }
    }

    let brush = held.brush(session).clone();
    let kept = planed(&brush);
    let given = given(tool.blades());
    let fresh = Exposed::of(session.opening, &brush, &source, tool.blades(), job.texture);
    // A copy's new faces carry the selected brush's, as TrenchBroom's
    // linked-group sync leaves them.
    let carried = match from {
        Some((original, motion)) => {
            carried(session, *original, motion, &pieces, job.tool, job.texture)
        }
        None => Vec::new(),
    };
    for warning in carried
        .iter()
        .flatten()
        .flat_map(|carried| carried.wrap_warnings(job.sizes))
    {
        session.notes.warn_once(warning);
    }
    let surface = |at: usize, plane: &Plane, points: &[DVec3; 3]| {
        carried
            .get(at)
            .and_then(Option::as_ref)
            .and_then(|carried| carried.surface(plane, points, job.sizes))
            .unwrap_or_else(|| fresh.surface(plane, points))
    };
    if let [piece] = &pieces[..] {
        let written = write(
            session,
            held,
            piece.clone(),
            &kept,
            &given,
            |plane, points| surface(0, plane, points),
        );
        if written {
            session.run.require_volume(vec![held.id], volume);
        }
        return written;
    }
    session.lock(held.object);
    let mut written = Vec::with_capacity(pieces.len());
    for (number, piece) in pieces.iter().enumerate() {
        let label = format!("{descriptor} (piece {})", number + 1);
        let faces = lines(session, &label, piece, &kept, &given, |plane, points| {
            surface(number, plane, points)
        });
        let Some(faces) = faces else {
            return false;
        };
        written.push((faces, piece.clone()));
    }
    match session.run.split_brush(held.id, written) {
        Ok(ids) => {
            session.run.require_volume(ids.clone(), volume);
            let source = session.index.descriptor(held.object).to_string();
            session
                .pieces
                .extend(ids.into_iter().map(|id: NodeId| (id, source.clone())));
        }
        Err(reason) => session.problems.push(format!("{descriptor}: {reason}")),
    }
    true
}
