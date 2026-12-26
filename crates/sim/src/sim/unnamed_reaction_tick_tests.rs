// Unnamed reactions shared by several plates, through the tick and the frame-end drain.
// See: context/lib/scripting.md §2 (Reaction composition)

use glam::Vec3;
use postretro_entities::reactions::system_commands::SystemReactionCommand;
use postretro_entities::{
    NamedReaction, ReactionDescriptor, SequenceStep, SequenceTarget, TriggerCommand,
};

use super::member_tick_test_fixtures::*;

const FIRST_PLATE: Vec3 = Vec3::ZERO;
const SECOND_PLATE: Vec3 = Vec3::new(20.0, 0.0, 0.0);
const EXTENT: Vec3 = Vec3::splat(2.0);

fn sound(name: &str) -> SequenceStep {
    SequenceStep {
        id: SequenceTarget::System,
        primitive: "playSound".into(),
        args: serde_json::json!({ "sound": name }),
    }
}

/// The same unnamed body, defined once per plate as a script loop does.
fn bind_shared(rig: &mut Rig, steps: Vec<SequenceStep>) {
    for center in [FIRST_PLATE, SECOND_PLATE] {
        let plate = rig.trigger("", TriggerCommand::Start, "auto_1");
        rig.bridge
            .insert_for_test(plate, center - EXTENT, center + EXTENT);
    }
    let shared = NamedReaction {
        name: "auto_1".into(),
        unnamed: true,
        descriptor: ReactionDescriptor::Sequence(steps),
    };
    rig.bind(vec![shared.clone(), shared]);
}

/// Sounds queued since the last call, in play order.
fn sounds(rig: &Rig) -> Vec<String> {
    rig.ctx
        .system_commands
        .take_ordered()
        .into_iter()
        .filter_map(|(_, command)| match command {
            SystemReactionCommand::PlaySound { sound, .. } => Some(sound),
            _ => None,
        })
        .collect()
}

#[test]
fn a_press_plays_an_unnamed_sound_defined_per_plate_once() {
    let mut rig = Rig::new();
    bind_shared(&mut rig, vec![sound("ding")]);
    let pawn = rig.local(AWAY);
    rig.frame();
    for plate in [FIRST_PLATE, SECOND_PLATE] {
        rig.place(pawn, plate);
        rig.frame();
        assert_eq!(sounds(&rig), ["ding"], "one sound for the press at {plate}");
    }
}

// A parked wait belongs to the plate that started it.
#[test]
fn a_second_plate_pressed_during_the_shared_unnamed_wait_plays_its_own_sound() {
    let mut rig = Rig::new();
    bind_shared(&mut rig, vec![wait(200.0), sound("ding")]);
    let pawn = rig.local(AWAY);
    rig.frame();
    rig.place(pawn, FIRST_PLATE);
    rig.frame();
    rig.place(pawn, SECOND_PLATE);
    rig.frame();
    assert_eq!(rig.scheduler.pending_len(), 2, "both waits are running");
    assert!(sounds(&rig).is_empty(), "neither wait has landed");
    rig.frames(20);
    assert_eq!(sounds(&rig), ["ding", "ding"]);
}
