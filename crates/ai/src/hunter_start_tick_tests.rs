// When the dev shadow hunter's claw starts, against the ticks recorded from its
// contact form before it became a strike.
// See: context/lib/entity_model.md §7c (Stances and attacks)

use super::*;

/// Metres on the ground plane, centre to centre: a rounding error inside the
/// claw's 1.8 m reach.
const APART: f32 = 1.79;

/// Ticks from `engage`'s entry to each claw, at 60 Hz, on a target standing
/// still in the claw's reach. Read from the contact attack at `7773bbbb`.
const CONTACT_STARTS: [usize; 7] = [1, 37, 73, 109, 146, 182, 218];

/// Ticks from `engage`'s entry to each start of the claw in four seconds of it,
/// and the health each took.
fn claw_starts() -> (Vec<usize>, Vec<f32>) {
    let floor = OpenFloor::wide();
    let (world, nav) = (floor.collision_world(), floor.nav_graph());
    let home = brute_home();
    let mut shipped = Shipped::new(dev_manifest(), home + Vec3::X * APART);
    let hunter = spawn_shipped(
        &mut shipped.reg,
        &shipped.manifest,
        &mut shipped.clips,
        "shadow_hunter",
        home,
    );
    let (mut engaged, mut starts, mut lost) = (None, Vec::new(), Vec::new());
    for tick in 0..(8.0 / DT) as usize {
        if engaged.is_some_and(|from| tick - from >= (4.0 / DT) as usize) {
            break;
        }
        let cooldown = shipped.cooldown(hunter, "claw");
        let hp = player_hp(&shipped.reg, shipped.player);
        shipped.tick_and_steer(&world, &nav);
        shipped.pose_rate(hunter);
        if engaged.is_none() && shipped.path(hunter).starts_with("engage") {
            engaged = Some(tick);
        }
        if shipped.cooldown(hunter, "claw") > cooldown {
            starts.push(tick - engaged.expect("the hunter claws only while engaged"));
            lost.push(hp - player_hp(&shipped.reg, shipped.player));
        }
    }
    (starts, lost)
}

#[test]
fn shipped_hunter_claws_start_on_the_ticks_their_contact_form_did() {
    let (starts, lost) = claw_starts();
    assert_eq!(starts, CONTACT_STARTS);
    assert!(
        lost.iter().all(|lost| *lost == 6.0),
        "each claw lands its 6 on its start tick: {lost:?}"
    );
}
