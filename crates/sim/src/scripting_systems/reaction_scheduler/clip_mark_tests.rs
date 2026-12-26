// Weapon clips' tails beside those that gameplay fires.
// See: context/lib/scripting.md §12 (Steps after a `wait`)

use postretro_entities::{
    FireOrigin, MachineSource, ScriptCtx, SequenceStep, SequenceTarget, SystemCommandFireContext,
};
use serde_json::json;

use super::{MAX_PENDING_REACTION_INSTANCES, ReactionScheduler, SchedulerRole};

/// A level's worth of either leaves the other its room.
#[test]
fn clip_mark_tails_fill_a_cap_of_their_own() {
    let clip = FireOrigin::ClipMark;
    let gameplay = FireOrigin::EveryMachine(MachineSource::OwnState);
    let tail = [SequenceStep {
        id: SequenceTarget::System,
        primitive: "rumble".into(),
        args: json!({ "strong": 0.3, "durationMs": 60 }),
    }];
    for (many, one) in [(&clip, &gameplay), (&gameplay, &clip)] {
        let ctx = ScriptCtx::new();
        let scheduler = ReactionScheduler::default();
        scheduler.set_role(SchedulerRole::Host);
        let enroll = |origin: &FireOrigin, reaction: &str| {
            ctx.system_commands
                .replace_fire_context(SystemCommandFireContext {
                    origin: origin.clone(),
                    ..Default::default()
                });
            scheduler.enroll_fired(&ctx, reaction, 0, &tail, 10, false);
        };
        for index in 0..=MAX_PENDING_REACTION_INSTANCES {
            enroll(many, &format!("beat_{index}"));
        }
        assert_eq!(scheduler.pending_len(), MAX_PENDING_REACTION_INSTANCES);
        enroll(one, "other");
        let parked = scheduler.pending_len();
        assert_eq!(parked, MAX_PENDING_REACTION_INSTANCES + 1, "{one:?}");
    }
}
