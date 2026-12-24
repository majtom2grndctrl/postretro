// Combat slots on a slope some enemies climb and others do not.
// See: context/lib/entity_model.md §7c (Routes and slopes)

use glam::Vec3;
use postretro_foundation::{GroundRef, SlopeParams};

use super::uncached_reference::select_combat_positions_batch_uncached;
use super::*;
use crate::collision::CollisionWorld;
use crate::nav::slope_course::{HEIGHT, SlopeCourse, lame};
use crate::nav::{MoverNav, NavGraph, NavScratch};

const FACE_DEG: f32 = 60.0;
const FACE_TOP: f32 = 9.0;
/// Every slot of a ring this wide round the target lies on the face.
const STANDOFF: f32 = 1.5;

struct Hillside {
    graph: NavGraph,
    world: CollisionWorld,
    floor: Vec3,
    target: Vec3,
}

/// A floor below a face wide enough to hold a whole ring of slots.
fn hillside() -> Hillside {
    let run = FACE_TOP / FACE_DEG.to_radians().tan();
    let course = SlopeCourse::turned(0.0)
        .floor([-12.0, 0.0], [-6.0, 6.0], 0.0)
        .ramp([0.0, run], [-6.0, 6.0], [0.0, FACE_TOP]);
    Hillside {
        graph: course.graph(),
        world: course.world(),
        floor: course.rest([-3.0, 0.0, 0.0], 0.0),
        target: course.on_ramp(0.5 * run, 0.0, FACE_DEG),
    }
}

impl Hillside {
    fn query<'a>(&'a self, claimant_id: u32, slopes: &'a SlopeParams) -> CombatQuery<'a> {
        let eye = Vec3::Y * 0.6;
        CombatQuery {
            claimant_id,
            agent_pos: self.floor + Vec3::Z * claimant_id as f32,
            agent_ground: GroundRef::World,
            agent_height: HEIGHT,
            agent_slopes: slopes,
            agent_on_unclimbable: false,
            engagement_radius: STANDOFF,
            target_pos: self.target,
            enemy_eye_offset: eye,
            target_aim: self.target + eye,
            combat_slot: None,
            scan_challengers: true,
            other_agents: &[],
            nav_graph: &self.graph,
            mover_nav: MoverNav::none(),
            collision_world: &self.world,
            path_length_score_weight: PATH_LENGTH_SCORE_WEIGHT,
            ring: None,
        }
    }
}

fn claims(queries: &[CombatQuery<'_>]) -> Vec<CombatAssignment> {
    let batch = select_combat_positions_batch(queries);
    let uncached = select_combat_positions_batch_uncached(queries, &mut NavScratch::new());
    assert_eq!(batch, uncached, "the shared cache changes no claim");
    batch
}

// They share one target and one batch, so what one of them can stand on must not
// answer for the other, whichever is scored first.
#[test]
fn only_an_enemy_that_climbs_the_face_claims_a_slot_on_it() {
    let hillside = hillside();
    let (climbs, poor) = (SlopeParams::default(), lame());
    let alone = |slopes| claims(&[hillside.query(1, slopes)])[0].candidate;
    let slot = alone(&climbs).expect("a slot on the face");
    assert!(
        slot.position.x > 0.2,
        "the slot is on the face: {}",
        slot.position
    );
    assert_eq!(alone(&poor), None);

    for (first, second, climber) in [(&climbs, &poor, 0), (&poor, &climbs, 1)] {
        let queries = [hillside.query(1, first), hillside.query(2, second)];
        let batch = claims(&queries);
        assert_eq!(
            batch[climber],
            claims(&queries[climber..=climber])[0],
            "the climber's claim is the one it makes alone"
        );
        assert_eq!(batch[1 - climber].candidate, None);
    }
}

// Equal slopes held by two enemies are one climber to the cache.
#[test]
fn enemies_with_equal_slopes_spread_over_the_face() {
    let hillside = hillside();
    let slopes = [SlopeParams::default(), SlopeParams::default()];
    let batch = claims(&[hillside.query(1, &slopes[0]), hillside.query(2, &slopes[1])]);
    let [Some(a), Some(b)] = [batch[0].candidate, batch[1].candidate] else {
        panic!("both claim a slot: {batch:?}");
    };
    assert!(crate::nav::distance_xz(a.position, b.position) > 0.5);
}
