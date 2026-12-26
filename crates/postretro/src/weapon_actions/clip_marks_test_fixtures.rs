// The engine's reaction machinery on one machine, for the events of a weapon's clips
// to fire into.
// See: context/lib/testing_guide.md

use std::cell::Cell;
use std::rc::Rc;

use postretro_entities::{
    EntityId, FireOrigin, NamedReaction, PrimitiveDescriptor, ReactionDescriptor, Recipients,
    ScriptCtx, SequenceStep, SequenceTarget, SystemReactionCommand,
};
use postretro_scripting_core::reaction_dispatch::dispatch_deferred_named_events_with_sequences;
use postretro_scripting_core::reaction_registry::{
    ReactionPrimitiveRegistry, SystemReactionRegistry,
};
use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
use postretro_sim::residual_drain::ResidualRegistries;
use postretro_sim::scripting_systems::reaction_scheduler::{
    ReactionScheduler, SchedulerRole, register_reaction_control_primitives,
};
use postretro_sim::scripting_systems::system_reactions::register_system_reaction_primitives;
use serde_json::{Value, json};

use super::run_clip_marks;

pub(super) type Commands = Vec<(Recipients, SystemReactionCommand)>;

pub(super) fn step(id: SequenceTarget, primitive: &str, args: Value) -> SequenceStep {
    SequenceStep {
        id,
        primitive: primitive.to_owned(),
        args,
    }
}

pub(super) fn system(primitive: &str, args: Value) -> SequenceStep {
    step(SequenceTarget::System, primitive, args)
}

pub(super) fn sound(key: &str) -> SequenceStep {
    system("playSound", json!({ "sound": key }))
}

pub(super) fn rumble() -> SequenceStep {
    system("rumble", json!({ "strong": 0.3, "durationMs": 60 }))
}

pub(super) fn wait(duration_ms: u32) -> SequenceStep {
    let args = json!({ "durationMs": duration_ms, "interruptible": false });
    step(SequenceTarget::Wait, "wait", args)
}

pub(super) fn fire(reaction: &str) -> SequenceStep {
    step(SequenceTarget::Fire, "fire", json!({ "event": reaction }))
}

pub(super) fn sequence(name: &str, steps: Vec<SequenceStep>) -> NamedReaction {
    NamedReaction {
        name: name.to_owned(),
        unnamed: false,
        descriptor: ReactionDescriptor::Sequence(steps),
    }
}

pub(super) fn primitive(
    name: &str,
    primitive: &str,
    tag: Option<&str>,
    on_complete: Option<&str>,
    args: Value,
) -> NamedReaction {
    NamedReaction {
        name: name.to_owned(),
        unnamed: false,
        descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
            primitive: primitive.to_owned(),
            target: None,
            kind: None,
            tag: tag.map(str::to_owned),
            on_complete: on_complete.map(str::to_owned),
            args,
        }),
    }
}

/// What each command presents, or `other`.
pub(super) fn presented(commands: &Commands) -> Vec<&'static str> {
    let commands = commands.iter();
    commands
        .map(|(_, command)| command.presentation_primitive().unwrap_or("other"))
        .collect()
}

/// Reactions over `ctx` in one role. Beside the engine's own primitives, `note` is a
/// step on one entity and `bump` a body on a tag's.
pub(super) struct Reactions {
    ctx: ScriptCtx,
    pub(super) scheduler: ReactionScheduler,
    sequence: SequencedPrimitiveRegistry,
    reaction: ReactionPrimitiveRegistry,
    system: SystemReactionRegistry,
    touched: Rc<Cell<usize>>,
}

impl Reactions {
    pub(super) fn new(ctx: &ScriptCtx, role: SchedulerRole) -> Self {
        Self::over(ctx, ReactionScheduler::default(), role)
    }

    pub(super) fn over(ctx: &ScriptCtx, scheduler: ReactionScheduler, role: SchedulerRole) -> Self {
        scheduler.set_role(role);
        let touched = Rc::new(Cell::new(0));
        let mut sequence = SequencedPrimitiveRegistry::new();
        register_reaction_control_primitives(&mut sequence, scheduler.clone());
        let noted = touched.clone();
        sequence.register("note", move |_, _| {
            noted.set(noted.get() + 1);
            Ok(())
        });
        let mut reaction = ReactionPrimitiveRegistry::new();
        let bumped = touched.clone();
        reaction.register("bump", move |_, targets, _| {
            bumped.set(bumped.get() + targets.len());
            Ok(())
        });
        let mut system = SystemReactionRegistry::new();
        register_system_reaction_primitives(&mut system);
        Self {
            ctx: ctx.clone(),
            scheduler,
            sequence,
            reaction,
            system,
            touched,
        }
    }

    pub(super) fn define(&self, reactions: Vec<NamedReaction>) {
        let mut content = self.ctx.data_registry.borrow_mut();
        content.populate_level(reactions, Vec::new(), &[]);
    }

    /// How many entities `note` and `bump` reached.
    pub(super) fn touched(&self) -> usize {
        self.touched.get()
    }

    fn registries(&self) -> ResidualRegistries<'_> {
        ResidualRegistries {
            sequence: &self.sequence,
            reaction: &self.reaction,
            system: &self.system,
        }
    }

    /// What one frame's clip events queue at once.
    pub(super) fn mark<'a>(
        &self,
        marks: impl IntoIterator<Item = (EntityId, &'a str)>,
    ) -> Commands {
        run_clip_marks(marks, self.registries(), &self.ctx);
        self.ctx.system_commands.take_ordered()
    }

    /// What `reaction` queues at once when gameplay fires it.
    pub(super) fn gameplay(&self, reaction: &str, origin: FireOrigin) -> Commands {
        let content = self.ctx.data_registry.borrow();
        let follow_ups = crate::drain_named_events_with_sequences(
            [(reaction, None)],
            origin,
            &content,
            &self.sequence,
            &self.reaction,
            &self.system,
            &self.ctx,
        );
        dispatch_deferred_named_events_with_sequences(
            follow_ups,
            &content,
            &self.sequence,
            &self.reaction,
            &self.system,
            &self.ctx,
        );
        self.ctx.system_commands.take_ordered()
    }

    /// Run a second of frames, by when every tail has landed, and return what they queue.
    pub(super) fn land(&self) -> Commands {
        for _ in 0..60 {
            self.scheduler.begin_frame();
            self.scheduler.evaluate(&[]);
            self.scheduler.drain_landings(
                &self.ctx.data_registry.borrow(),
                &self.sequence,
                &self.reaction,
                &self.system,
                &self.ctx,
            );
        }
        assert_eq!(self.scheduler.pending_len(), 0, "every tail landed");
        self.ctx.system_commands.take_ordered()
    }
}
