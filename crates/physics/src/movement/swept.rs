// Swept own-movement primitives shared by the player substrate and the agent controller.
// See: context/lib/movement.md §1, §7

use glam::Vec3;

use crate::collision::moving::{CollisionSource, CombinedCollisionWorld};
use crate::collision::{CollisionCapsule, OVERLAP_TOLERANCE, SKIN_DISTANCE};
use crate::movement::mover_carry::ground_ref_from_hit;
use crate::movement::surface_follow;
use postretro_foundation::GroundRef;

/// A controller's step tuning for [`step_up`] and [`snap_to_floor`]. The
/// primitives are geometry; when to call them and with which values stays each
/// controller's policy.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepParams {
    /// Tallest riser climbed in one tick. Zero or less disables step-up and
    /// snap-to-floor.
    pub step_height: f32,
    /// Lift past `step_height` so the capsule clears the step's top edge. Must
    /// exceed `SKIN_DISTANCE`.
    pub lift_margin: f32,
    /// Minimum contact normal `y` that counts as floor.
    pub cos_walkable: f32,
}

impl StepParams {
    /// Tallest top that [`step_up`] climbs, in metres above the feet of a body
    /// standing at the riser's foot: the lift leaves at least one skin width over
    /// such a top beyond the skin the feet already rest at. The vault probe
    /// refuses tops at or below it, so on level ground no height falls between
    /// the two.
    /// Foundation's `STEP_UP_LIMIT_MARGIN` restates the player's
    /// `lift_margin - 2 · SKIN_DISTANCE` for descriptor validation, which cannot
    /// depend on physics; a vault test pins the two together.
    pub fn step_up_limit(&self) -> f32 {
        self.step_height + self.lift_margin - 2.0 * SKIN_DISTANCE
    }
}

/// Move the capsule by `delta`, stopping [`OVERLAP_TOLERANCE`] short of the
/// first surface on the way, so a body that starts clear ends clear. Own
/// movement that no slide sweep or skin cast already proves (the floor push,
/// the free advance, the stuck-stop rollback) moves through it. Movers count,
/// like every movement cast through `collision`.
pub fn swept_move(
    collision: &CombinedCollisionWorld<'_>,
    position: Vec3,
    capsule: CollisionCapsule,
    delta: Vec3,
) -> Vec3 {
    let distance = delta.length();
    // Also rejects a non-finite delta, which has no direction to sweep along.
    if !(distance > 0.0 && distance.is_finite()) {
        return position;
    }
    let direction = delta / distance;
    let hit = collision.cast_capsule_to(
        position,
        &capsule.parry(),
        direction,
        distance,
        OVERLAP_TOLERANCE,
    );
    match hit {
        Some(hit) => position + direction * hit.time_of_impact.clamp(0.0, distance),
        None => position + delta,
    }
}

/// Spots past a riser where [`step_up`] looks for its top. A top narrower than
/// the capsule may hold it at only some of them.
const STEP_UP_SPOTS: u32 = 4;

/// Least room past the riser for a step-up: less gains no ground.
const STEP_UP_MIN_ADVANCE: f32 = 0.02;

/// How far past a touched edge its top is looked for.
const EDGE_TOP_INSET: f32 = 0.01;

/// Ramp faces a capsule may touch at once, as where a curved ramp's facets meet.
const MAX_TOUCHED_FACES: u32 = 4;

/// What blocks the horizontal motion, as [`step_up`] found it.
#[derive(Debug, Clone, Copy)]
struct Riser {
    /// Horizontal distance to contact.
    distance: f32,
    /// How far the ground at the riser's foot lies above the lowest point of the
    /// body's skin. Never below zero, and zero on level ground.
    climb: f32,
}

/// The wall-like surface ahead of a capsule moving along the unit horizontal
/// `dir`, within `reach`.
///
/// A body on an uphill slope touches the slope before any riser, so the sweep
/// then runs along that face. An edge never turns it by its own contact normal,
/// which a curb's can report as walkable: touching one, as at a ramp's crest,
/// the sweep follows the slope the body stands on, and finds no riser if the
/// edge blocks that path as well. A riser met along a slope counts only within
/// `travel`, this tick's horizontal distance: until it is that close the body
/// simply follows the ramp, and the lift never has to make up a long climb.
fn riser_ahead(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    dir: Vec3,
    reach: f32,
    travel: f32,
    cos_walkable: f32,
) -> Option<Riser> {
    let shape = capsule.parry();
    // The horizontal part stays `dir`, so lengths along it are horizontal.
    let mut heading = dir;
    let mut reach = reach;
    let mut slope = None;
    for _ in 0..=MAX_TOUCHED_FACES {
        let stretch = heading.length();
        let hit = collision.cast_capsule(position, &shape, heading / stretch, reach * stretch)?;
        let distance = hit.time_of_impact / stretch;
        let met_at = position + heading * distance;
        if hit.normal.y.abs() < cos_walkable {
            // A body against the riser meets it before the slope it stands on.
            let climb = slope
                .or_else(|| {
                    surface_follow::carrying_slope(collision, capsule, position, cos_walkable)
                })
                .map_or(0.0, |slope| {
                    let riser = (met_at, hit.normal);
                    climb_to_foot(collision, capsule, position, slope, riser, cos_walkable)
                });
            return (distance < reach).then_some(Riser { distance, climb });
        }
        // Off the face, not along the sweep: a gentle slope a hair away is met
        // centimetres on.
        let gap = -hit.normal.dot(heading) * distance;
        if hit.normal.y <= 0.0 || gap > SKIN_DISTANCE {
            return None;
        }
        let face =
            surface_follow::touched_face(collision, capsule, met_at, hit.normal).or_else(|| {
                surface_follow::carrying_slope(collision, capsule, position, cos_walkable)
            })?;
        let along = surface_follow::along(dir, face.normal);
        if along.y <= heading.y {
            return None;
        }
        heading = along;
        reach = travel + SKIN_DISTANCE;
        slope = Some(face);
    }
    None
}

/// How far the ground at the foot of a riser lies above the lowest point of the
/// skin of a body at `position`, carried by `slope`. The capsule meets the riser
/// at `met_at`, with contact normal `riser`. Never below zero: beside or below
/// the body a riser is measured from the feet, as on level ground.
///
/// The floor is looked for rather than taken from the slope, which may end in a
/// landing before the riser. It counts no higher than the slope: a trim standing
/// above that fits under the round bottom, and the body never stands on it. A
/// trim on a landing below the slope's line still counts.
fn climb_to_foot(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    slope: surface_follow::Face,
    (met_at, riser): (Vec3, Vec3),
    cos_walkable: f32,
) -> f32 {
    let skinned = capsule.radius + SKIN_DISTANCE;
    let ground = position.y - capsule.half_height - skinned;
    let slope_y = |at: Vec3| {
        let (x, z) = (at.x - slope.point.x, at.z - slope.point.z);
        slope.point.y - (slope.normal.x * x + slope.normal.z * z) / slope.normal.y
    };
    let flat = Vec3::new(riser.x, 0.0, riser.z);
    let outward = flat.normalize_or_zero();
    let mut foot = met_at - flat * skinned + outward * EDGE_TOP_INSET;
    for _ in 0..2 {
        let reach = foot.y - ground + SKIN_DISTANCE;
        let Some(hit) = collision.cast_ray(foot, Vec3::NEG_Y, reach) else {
            break;
        };
        let found = foot.y - hit.time_of_impact;
        if hit.normal.y >= cos_walkable {
            return (found.min(slope_y(foot)) - ground).max(0.0);
        }
        // A leaning riser's own face, which reaches the slope further out.
        let steepness = Vec3::new(hit.normal.x, 0.0, hit.normal.z).length();
        let above = (found - slope_y(foot)).max(0.0);
        foot += outward * (above * hit.normal.y.max(0.0) / steepness + EDGE_TOP_INSET);
    }
    0.0
}

/// Returns the lifted position when a step-up is warranted: a wall-like surface
/// blocks the horizontal motion, and past it the lifted capsule comes down on a
/// walkable top no higher than [`StepParams::step_up_limit`]. On an uphill slope
/// that height counts from the riser's foot, not from the lower ground the feet
/// are on, so a slope makes no step taller.
/// Contact height decides, so the capsule's rounded edge neither lets a taller
/// ledge in nor keeps a stair out whose next riser stands close. Returns `None`
/// for pure walls, so the slide loop handles them by plane projection without a
/// step-height intra-tick excursion.
pub fn step_up(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    horizontal_velocity: Vec3,
    remaining_dt: f32,
    params: StepParams,
) -> Option<Vec3> {
    let horiz_speed = horizontal_velocity.length();
    let step_height = params.step_height;
    if horiz_speed <= 1e-4 || step_height <= 0.0 {
        return None;
    }
    let shape = capsule.parry();
    let radius = capsule.radius;
    let dir = horizontal_velocity / horiz_speed;
    let travel = horiz_speed * remaining_dt;
    let probe_dist = travel.max(step_height + radius);
    let cast =
        |from: Vec3, dir: Vec3, max_toi: f32| collision.cast_capsule(from, &shape, dir, max_toi);

    // 1. Is a wall-like obstacle in front?
    let riser = riser_ahead(
        collision,
        capsule,
        position,
        dir,
        probe_dist,
        travel,
        params.cos_walkable,
    )?;

    // 2. Is the lifted capsule clear of the obstacle? The rise is a skin cast,
    // like a slide sweep, so a ceiling lower than the full lift caps it a skin
    // short: a step whose top has room for the capsule still steps up, one
    // without room is refused below, and the lift never commits into the
    // ceiling. Stopping a skin short (not `swept_move`'s tolerance) leaves the
    // lifted capsule at the band's edge, where a slide along the ceiling is
    // tangent; deeper in the band its coplanar seams tilt the contact normal
    // and refuse the forward probe.
    let lift = step_height + params.lift_margin + riser.climb;
    let rise = cast(position, Vec3::Y, lift).map_or(lift, |h| h.time_of_impact.clamp(0.0, lift));
    let lifted = position + Vec3::Y * rise;

    // 3. How far past the riser may the lifted capsule go? Its centre need not
    // pass the riser by more than its own radius, and a next riser may stop it
    // sooner.
    let reach = riser.distance + radius + SKIN_DISTANCE;
    let clear = cast(lifted, dir, reach).map_or(reach, |h| h.time_of_impact.min(reach));
    if clear < riser.distance + STEP_UP_MIN_ADVANCE {
        return None;
    }

    // 4. Does it come down on a walkable top within the step somewhere there?
    // At decision time the capsule centre is still over the lower floor, so
    // probing straight down from `lifted` would miss a top that only exists
    // past the riser.
    let feet = position.y - capsule.half_height - radius;
    let highest = feet + riser.climb + params.step_up_limit();
    let fits = |spot: Vec3| {
        let Some(hit) = cast(spot, Vec3::NEG_Y, step_height + riser.climb + 0.1) else {
            return false;
        };
        let foot = spot - Vec3::Y * (hit.time_of_impact + capsule.half_height);
        let contact = foot - hit.normal * (radius + SKIN_DISTANCE);
        contact.y <= highest
            && (hit.normal.y >= params.cos_walkable
                || edge_has_top(collision, contact, hit.normal, params.cos_walkable))
    };
    (1..=STEP_UP_SPOTS)
        .map(|spot| {
            let past = (clear - riser.distance) * spot as f32 / STEP_UP_SPOTS as f32;
            lifted + dir * (riser.distance + past)
        })
        .any(fits)
        .then_some(lifted)
}

/// Whether `contact`, touched at the steep `normal`, is the edge of a walkable
/// top rather than a point on a steep face, which goes on rising behind it.
fn edge_has_top(
    collision: &CombinedCollisionWorld<'_>,
    contact: Vec3,
    normal: Vec3,
    cos_walkable: f32,
) -> bool {
    let inward = Vec3::new(-normal.x, 0.0, -normal.z).normalize_or_zero();
    collision
        .cast_ray(
            contact + inward * EDGE_TOP_INSET + Vec3::Y * EDGE_TOP_INSET,
            Vec3::NEG_Y,
            2.0 * EDGE_TOP_INSET,
        )
        .is_some_and(|hit| hit.normal.y >= cos_walkable)
}

/// How far below a pose [`snap_to_floor`] looks: a level step-up's lift plus a skin
/// width and headroom, so a body that stepped down a riser or rode a floor push
/// still finds its floor.
pub fn ground_stick_reach(params: StepParams) -> f32 {
    params.step_height + params.lift_margin + SKIN_DISTANCE + 0.03
}

/// A walkable floor found below a pose.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloorBelow {
    /// How far the capsule drops to rest a skin width above what stops it: the
    /// floor, or for [`snap_to_floor`] perched beside a riser, the edge.
    pub drop: f32,
    pub normal: Vec3,
    pub ground: GroundRef,
    /// Whether the floor is a blocking volume's own top, which carries no route.
    pub on_volume: bool,
}

/// The floor probe: a swept capsule down-cast within `max_down`, then a
/// centre-ray fallback. Reads collision only, so it classifies a pose without
/// moving it (a teleport arrival). [`snap_to_floor`] moves a body, by
/// [`resting_floor`].
pub fn floor_below(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    max_down: f32,
    cos_walkable: f32,
) -> Option<FloorBelow> {
    collision
        .cast_capsule(position, &capsule.parry(), Vec3::NEG_Y, max_down)
        .filter(|h| h.normal.y >= cos_walkable)
        .map(|h| FloorBelow {
            drop: h.time_of_impact,
            normal: h.normal,
            ground: ground_ref_from_hit(h),
            on_volume: h.source() == CollisionSource::Volume,
        })
        .or_else(|| floor_under_centre(collision, capsule, position, max_down, cos_walkable))
}

/// Wall-normal preference fallback: when the capsule is pressed against a wall
/// the swept down-cast may report the wall's normal first (n.y ≈ 0). Without a
/// fallback that silently latches the body above the floor. A thin ray from the
/// capsule centre straight down ignores wall geometry on the side and finds the
/// floor below. It proves nothing beside the capsule, and measures the drop as
/// over level floor: over a slope the body comes to rest before it.
fn floor_under_centre(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    max_down: f32,
    cos_walkable: f32,
) -> Option<FloorBelow> {
    let reach = capsule.half_height + capsule.radius;
    let h = collision.cast_ray(position, Vec3::NEG_Y, max_down + reach)?;
    if h.normal.y < cos_walkable {
        return None;
    }
    // Ray TOI is the distance from the capsule centre to the surface; the
    // capsule rests with its lower hemisphere `reach` below centre, separated by
    // SKIN_DISTANCE.
    let drop = h.time_of_impact - (reach + SKIN_DISTANCE);
    // Only downward; the ray's length keeps it within `max_down`.
    (drop > 0.0).then(|| FloorBelow {
        drop,
        normal: h.normal,
        ground: ground_ref_from_hit(h),
        on_volume: h.source() == CollisionSource::Volume,
    })
}

/// Snap-to-floor (ground-stick): drop the capsule onto a walkable floor within
/// [`ground_stick_reach`], returning the snapped position and the floor. `None`
/// when no floor is in reach, or when `params.step_height` is zero or less.
///
/// `climbed` is how far the sweep rose. A step-up from a slope, or following a
/// curb's edge or a ramp past its top, carries a body higher than the usual reach,
/// and it still ends on any floor no lower than it began.
pub fn snap_to_floor(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    params: StepParams,
    climbed: f32,
) -> Option<(Vec3, FloorBelow)> {
    if params.step_height <= 0.0 {
        return None;
    }
    let floor = resting_floor(
        collision,
        capsule,
        position,
        ground_stick_reach(params).max(climbed + 2.0 * SKIN_DISTANCE),
        params.cos_walkable,
    )?;
    Some((position - Vec3::Y * floor.drop, floor))
}

/// The floor [`snap_to_floor`] rests a pose on, without moving it: as
/// [`floor_below`], but beside an edge it is the edge that holds the body, and
/// the floor under its centre may be a slope further down. The drop never passes
/// `max_down`. Reads collision only, so a body that takes no sweep this tick is
/// classified as one that does.
pub fn resting_floor(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    max_down: f32,
    cos_walkable: f32,
) -> Option<FloorBelow> {
    let met = collision.cast_capsule(position, &capsule.parry(), Vec3::NEG_Y, max_down);
    if let Some(h) = met.filter(|h| h.normal.y >= cos_walkable) {
        return Some(FloorBelow {
            drop: h.time_of_impact,
            normal: h.normal,
            ground: ground_ref_from_hit(h),
            on_volume: h.source() == CollisionSource::Volume,
        });
    }
    // At rest the capsule stands this much higher over a face than over level
    // floor, so the ray looks that much further for the same drop.
    let stands_higher = |cos: f32| (capsule.radius + SKIN_DISTANCE) * (1.0 / cos - 1.0);
    let ray_down = max_down + stands_higher(cos_walkable);
    let floor = floor_under_centre(collision, capsule, position, ray_down, cos_walkable)
        .filter(|floor| floor.drop + SKIN_DISTANCE <= max_down + stands_higher(floor.normal.y))?;
    // The ray found the floor past an edge the sweep met first: beside a riser
    // the capsule rests on the edge instead of sinking its side into it. It still
    // counts as grounded, as before, but on what stopped it: a body perched on a
    // static edge must not ride a mover the ray found below it. The drop stops a
    // skin short, like a slide sweep, so the next tick's casts start at the
    // band's edge.
    match met.filter(|edge| edge.time_of_impact < floor.drop) {
        Some(edge) => Some(FloorBelow {
            drop: edge.time_of_impact.max(0.0),
            ground: ground_ref_from_hit(edge),
            on_volume: edge.source() == CollisionSource::Volume,
            ..floor
        }),
        // Just past a crest the body would rest on the crest, not on the face.
        None => (floor.drop <= max_down).then_some(floor),
    }
}
