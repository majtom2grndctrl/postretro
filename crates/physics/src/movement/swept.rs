// Swept own-movement primitives shared by the player substrate and the agent controller.
// See: context/lib/movement.md §1, §7

use glam::Vec3;

use crate::collision::moving::{
    CombinedCollisionWorld, cast_capsule_combined_parry, cast_capsule_combined_to,
    cast_ray_combined_parry,
};
use crate::collision::{CollisionCapsule, OVERLAP_TOLERANCE, SKIN_DISTANCE};
use crate::movement::mover_carry::ground_ref_from_hit;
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
    /// Tallest top, metres above the feet, that [`step_up`] climbs: the lift
    /// leaves at least one skin width over such a top beyond the skin the feet
    /// already rest at. The vault probe refuses tops at or below it, so no
    /// height falls between the two. Foundation's `STEP_UP_LIMIT_MARGIN`
    /// restates the player's `lift_margin - 2 · SKIN_DISTANCE` for descriptor
    /// validation, which cannot depend on physics; a vault test pins the two
    /// together.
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
    let hit = cast_capsule_combined_to(
        collision.static_world,
        collision.movers,
        collision.poses,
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

/// Returns the lifted position when a step-up is warranted: a wall-like surface
/// blocks the horizontal motion, and past it the lifted capsule comes down on a
/// walkable top no higher than [`StepParams::step_up_limit`] above the feet.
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
    let probe_dist = (horiz_speed * remaining_dt).max(step_height + radius);
    let cast = |from: Vec3, dir: Vec3, max_toi: f32| {
        cast_capsule_combined_parry(
            collision.static_world,
            collision.movers,
            collision.poses,
            from,
            &shape,
            dir,
            max_toi,
        )
    };

    // 1. Is a wall-like obstacle in front?
    let probe = cast(position, dir, probe_dist)?;
    if !(probe.time_of_impact < probe_dist && probe.normal.y.abs() < params.cos_walkable) {
        return None;
    }

    // 2. Is the lifted capsule clear of the obstacle? The rise is a skin cast,
    // like a slide sweep, so a ceiling lower than the full lift caps it a skin
    // short: a step whose top has room for the capsule still steps up, one
    // without room is refused below, and the lift never commits into the
    // ceiling. Stopping a skin short (not `swept_move`'s tolerance) leaves the
    // lifted capsule at the band's edge, where a slide along the ceiling is
    // tangent; deeper in the band its coplanar seams tilt the contact normal
    // and refuse the forward probe.
    let lift = step_height + params.lift_margin;
    let rise = cast(position, Vec3::Y, lift).map_or(lift, |h| h.time_of_impact.clamp(0.0, lift));
    let lifted = position + Vec3::Y * rise;

    // 3. How far past the riser may the lifted capsule go? Its centre need not
    // pass the riser by more than its own radius, and a next riser may stop it
    // sooner.
    let reach = probe.time_of_impact + radius + SKIN_DISTANCE;
    let clear = cast(lifted, dir, reach).map_or(reach, |h| h.time_of_impact.min(reach));
    if clear < probe.time_of_impact + STEP_UP_MIN_ADVANCE {
        return None;
    }

    // 4. Does it come down on a walkable top within the step somewhere there?
    // At decision time the capsule centre is still over the lower floor, so
    // probing straight down from `lifted` would miss a top that only exists
    // past the riser.
    let feet = position.y - capsule.half_height - radius;
    let highest = feet + params.step_up_limit();
    let fits = |spot: Vec3| {
        let Some(hit) = cast(spot, Vec3::NEG_Y, step_height + 0.1) else {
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
            let past = (clear - probe.time_of_impact) * spot as f32 / STEP_UP_SPOTS as f32;
            lifted + dir * (probe.time_of_impact + past)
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
    cast_ray_combined_parry(
        collision.static_world,
        collision.movers,
        collision.poses,
        contact + inward * EDGE_TOP_INSET + Vec3::Y * EDGE_TOP_INSET,
        Vec3::NEG_Y,
        2.0 * EDGE_TOP_INSET,
    )
    .is_some_and(|hit| hit.normal.y >= cos_walkable)
}

/// How far below a pose [`snap_to_floor`] looks: the step-up lift plus a skin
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
}

/// The floor probe: a swept capsule down-cast within `max_down`, then a
/// centre-ray fallback. Reads collision only, so it classifies a pose without
/// moving it (a teleport arrival); [`snap_to_floor`] is the moving caller.
pub fn floor_below(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    max_down: f32,
    cos_walkable: f32,
) -> Option<FloorBelow> {
    probe_floor(collision, capsule, position, max_down, cos_walkable).map(|(floor, _)| floor)
}

/// Where a [`FloorBelow`] came from: the swept down-cast already proved its
/// drop clear; the centre ray proved nothing beside the capsule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FloorSource {
    Sweep,
    CentreRay,
}

fn probe_floor(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    max_down: f32,
    cos_walkable: f32,
) -> Option<(FloorBelow, FloorSource)> {
    if let Some(h) = cast_capsule_combined_parry(
        collision.static_world,
        collision.movers,
        collision.poses,
        position,
        &capsule.parry(),
        Vec3::NEG_Y,
        max_down,
    ) && h.normal.y >= cos_walkable
    {
        let floor = FloorBelow {
            drop: h.time_of_impact,
            normal: h.normal,
            ground: ground_ref_from_hit(h),
        };
        return Some((floor, FloorSource::Sweep));
    }
    // Wall-normal preference fallback: when the capsule is pressed against a
    // wall the swept down-cast may report the wall's normal first (n.y ≈ 0).
    // Without a fallback that silently latches the body above the floor. A thin
    // ray from the capsule centre straight down ignores wall geometry on the
    // side and finds the floor below.
    let reach = capsule.half_height + capsule.radius;
    let h = cast_ray_combined_parry(
        collision.static_world,
        collision.movers,
        collision.poses,
        position,
        Vec3::NEG_Y,
        max_down + reach,
    )?;
    if h.normal.y < cos_walkable {
        return None;
    }
    // Ray TOI is the distance from the capsule centre to the surface; the
    // capsule rests with its lower hemisphere `reach` below centre, separated by
    // SKIN_DISTANCE.
    let drop = h.time_of_impact - (reach + SKIN_DISTANCE);
    // Only downward, and only within the envelope the swept down-cast covered.
    (drop > 0.0 && drop <= max_down).then(|| {
        let floor = FloorBelow {
            drop,
            normal: h.normal,
            ground: ground_ref_from_hit(h),
        };
        (floor, FloorSource::CentreRay)
    })
}

/// Snap-to-floor (ground-stick): drop the capsule onto a walkable floor within
/// [`ground_stick_reach`], returning the snapped position and the floor. `None`
/// when no floor is in reach, or when `params.step_height` is zero or less.
///
/// `climbed` is how far the sweep rose. Following a curb's edge or a ramp past
/// its top carries a fast body higher than the usual reach, and it still ends on
/// any floor no lower than it began.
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

/// The floor [`snap_to_floor`] rests a pose on, without moving it: the
/// [`floor_below`] probe, then the perched rule. Reads collision only, so a
/// body that takes no sweep this tick is classified as one that does.
pub fn resting_floor(
    collision: &CombinedCollisionWorld<'_>,
    capsule: CollisionCapsule,
    position: Vec3,
    max_down: f32,
    cos_walkable: f32,
) -> Option<FloorBelow> {
    let (floor, source) = probe_floor(collision, capsule, position, max_down, cos_walkable)?;
    match source {
        FloorSource::Sweep => Some(floor),
        // The ray found the floor past an edge the sweep met first, so the drop
        // is swept: beside a riser the capsule rests on the edge instead of
        // sinking its side into it. It still counts as grounded, as before, but
        // on what stopped it: a body perched on a static edge must not ride a
        // mover the ray found below it. The drop stops a skin short, like a
        // slide sweep, so the next tick's casts start at the band's edge.
        FloorSource::CentreRay => {
            let stop = cast_capsule_combined_parry(
                collision.static_world,
                collision.movers,
                collision.poses,
                position,
                &capsule.parry(),
                Vec3::NEG_Y,
                floor.drop,
            )
            .filter(|hit| hit.time_of_impact < floor.drop);
            let Some(stop) = stop else {
                return Some(floor);
            };
            Some(FloorBelow {
                drop: stop.time_of_impact.clamp(0.0, floor.drop),
                ground: ground_ref_from_hit(stop),
                ..floor
            })
        }
    }
}
