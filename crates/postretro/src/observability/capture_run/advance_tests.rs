// What a capture run moves the first-person weapon by: its actions, and none of
// the player's view feel.
// See: context/lib/movement.md §1

use postretro_foundation::{ReloadStyle, ViewmodelMotionDescriptor};

use super::*;
use crate::viewmodel::motion::motion_test_fixtures::{
    Press, Rig, TICK_60, every_channel, reload_dip, weapon,
};
use crate::viewmodel::motion::offset::ViewmodelOffset;

/// The weapon's offset after each tick of a pawn that lands, fires and reloads.
fn offsets(motion: ViewmodelMotionDescriptor) -> Vec<ViewmodelOffset> {
    let held = weapon(0, 0)
        .with(motion)
        .reloading(ReloadStyle::PerShell, 500, 3);
    let mut rig = Rig::new(&[held]);
    let mut presentation = PresentationState::new();
    let models = HitZoneStore::new();
    step_weapon(WeaponStep::default(), &mut presentation, &rig.ctx, &models);
    let (mut landed, mut fired) = (false, false);
    let offsets = (0..90)
        .map(|tick| {
            if tick == 5 {
                rig.lift(rig.pawn, 0.5);
            }
            rig.host_tick(match tick {
                40 => Press::Fire,
                45 => Press::Reload,
                _ => Press::Nothing,
            });
            landed |= rig.movement_events.iter().any(|e| e.address == "landed");
            fired |= rig.weapon_events.iter().any(|e| e.address == "activate");
            let step = WeaponStep {
                ticks: 1,
                alpha: TICK_END,
                dt: TICK_60,
                weapon_events: &rig.weapon_events,
                movement_events: &rig.movement_events,
                outcome: None,
            };
            step_weapon(step, &mut presentation, &rig.ctx, &models);
            rig.weapon_events.clear();
            rig.movement_events.clear();
            presentation.viewmodel_motion.offset()
        })
        .collect();
    assert!(landed && fired, "landed {landed}, fired {fired}");
    offsets
}

// The dip shows; a landing, a shot and standing idle do not.
#[test]
fn viewmodel_step_shows_the_reload_dip_and_no_view_feel() {
    let dip_alone = offsets(reload_dip(0.2, 0.2));
    assert!(
        dip_alone[..45]
            .iter()
            .all(|offset| *offset == ViewmodelOffset::REST)
    );
    assert_ne!(dip_alone[60], ViewmodelOffset::REST, "mid-reload");
    assert_eq!(offsets(every_channel()), dip_alone);
}
