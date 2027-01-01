// What a command that waited for a held level brings with it as it runs.
// See: context/lib/scripting.md §12 (Commands to a held level)

use std::cell::RefCell;
use std::rc::Rc;

use postretro_entities::SystemCommandFireContext;
use postretro_entities::reactions::system_commands::{FireOrigin, FireSubject};
use postretro_foundation::Seat;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::data_descriptors::{NamedReaction, PrimitiveDescriptor, ReactionDescriptor};
use crate::reaction_dispatch::{NamedEventDispatchContext, fire_named_event_with_sequences};

/// What the player who set off an event is to the commands it issues.
fn set_off() -> SystemCommandFireContext {
    SystemCommandFireContext {
        source: "hurt".into(),
        origin: FireOrigin::HostOnly(FireSubject::PlayerEvent {
            player: Some(Seat(1)),
        }),
        ..Default::default()
    }
}

/// Primitives that note the context they run in: one on a tag, one on nobody.
struct Rig {
    ctx: ScriptCtx,
    data: DataRegistry,
    sequences: SequencedPrimitiveRegistry,
    reactions: ReactionPrimitiveRegistry,
    systems: SystemReactionRegistry,
    ran_in: Rc<RefCell<Vec<SystemCommandFireContext>>>,
}

impl Rig {
    fn new(primitive: &str) -> Self {
        let ctx = ScriptCtx::new();
        let ran_in = Rc::new(RefCell::new(Vec::new()));
        let mut reactions = ReactionPrimitiveRegistry::new();
        let (queue, seen) = (ctx.system_commands.clone(), Rc::clone(&ran_in));
        reactions.register("boom", move |_, _, _| {
            seen.borrow_mut().push(queue.fire_context());
            Ok(())
        });
        let mut systems = SystemReactionRegistry::new();
        let seen = Rc::clone(&ran_in);
        systems.register("after", move |_, queue| {
            seen.borrow_mut().push(queue.fire_context());
            Ok(())
        });
        let reaction =
            |name: &str, primitive: &str, tag: Option<&str>, then: Option<&str>| NamedReaction {
                name: name.into(),
                unnamed: false,
                descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                    primitive: primitive.into(),
                    target: None,
                    kind: None,
                    tag: tag.map(str::to_owned),
                    on_complete: then.map(str::to_owned),
                    args: serde_json::json!({ "slot": "xp", "delta": 1.0 }),
                }),
            };
        let mut data = DataRegistry::new();
        data.populate_level(
            vec![
                reaction("hurt", primitive, Some("door"), Some("then")),
                reaction("then", "after", None, None),
            ],
            Vec::new(),
            &[],
        );
        Self {
            ctx,
            data,
            sequences: SequencedPrimitiveRegistry::new(),
            reactions,
            systems,
            ran_in,
        }
    }

    fn fire(&self) {
        let SystemCommandFireContext { source, origin, .. } = set_off();
        let context = NamedEventDispatchContext {
            origin,
            source,
            values: &[],
            emitter: None,
        };
        fire_named_event_with_sequences(
            "hurt",
            &self.data,
            &self.sequences,
            &self.reactions,
            &self.systems,
            &self.ctx,
            Some(context),
        );
    }

    fn run_held(&self) {
        run_held_commands(
            self.ctx.held_commands.take(),
            &self.data,
            &self.sequences,
            &self.reactions,
            &self.systems,
            &self.ctx,
        );
    }
}

#[test]
fn a_command_that_waited_runs_as_issued_and_names_nobody_to_what_follows() {
    let rig = Rig::new("boom");
    rig.ctx.registry.borrow_mut().hold_level();
    rig.fire();
    assert!(rig.ran_in.borrow().is_empty());
    rig.ctx.registry.borrow_mut().release_level_hold();

    let now = SystemCommandFireContext {
        source: "levelLoad".into(),
        ..Default::default()
    };
    rig.ctx.system_commands.replace_fire_context(now.clone());
    rig.run_held();
    let ran_in = rig.ran_in.borrow();
    assert_eq!(ran_in[0], set_off());
    assert_eq!(ran_in[1].origin, FireOrigin::HostOnly(FireSubject::None));
    assert_eq!(ran_in.len(), 2);
    assert_eq!(rig.ctx.system_commands.fire_context(), now);
}

#[test]
fn a_write_to_a_players_own_slot_waits_for_no_level() {
    for (primitive, waits) in [("addSlot", 0), ("boom", 2)] {
        let rig = Rig::new(primitive);
        rig.ctx.owner_slot_writes_enabled.set(true);
        rig.ctx.registry.borrow_mut().hold_level();
        rig.fire();
        let held = rig.ctx.held_commands.take();
        assert_eq!(held.len(), waits, "{primitive}, and what follows it");
    }
}

// It may be one the level declares.
#[test]
fn an_event_nothing_answers_is_told_only_once_the_levels_set_is_there() {
    let mut rig = Rig::new("boom");
    for awaits in [true, false] {
        rig.data.awaits_level_set = awaits;
        let log = LogCapture::start();
        dispatch_deferred_named_events_with_sequences(
            [("nobody".to_string(), FireOrigin::default())],
            &rig.data,
            &rig.sequences,
            &rig.reactions,
            &rig.systems,
            &rig.ctx,
        );
        let told = "does not match an active composed reaction";
        if awaits {
            log.assert_not_logged(log::Level::Warn, told);
        } else {
            log.assert_logged_once(log::Level::Warn, told);
        }
    }
}
