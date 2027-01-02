//! A level in play and one held past its door, whose reactions and the mod's
//! say what they did, played a frame at a time by the frame's own functions.
//! See: context/lib/boot_sequence.md §3 (The hold)

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use postretro_entities::data_descriptors::HealthDescriptor;
use postretro_entities::provenance::DescriptorProvenance;
use postretro_entities::{
    ComponentKind, EntityId, GroupKind, GroupTarget, NamedReaction, PrimitiveDescriptor,
    ReactionDescriptor, ScopedCrossing, ScopedReaction, SlotRecord, SlotSchema, SlotType,
    SlotValue, Transform,
};
use postretro_entities::{ReplicationScope, SlotOwnership};
use postretro_foundation::{IrNode, IrValue};
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::data_descriptors::{
    CrossingCondition, CrossingDescriptor, PlayerEventDescriptor, PlayerEventEdge,
    PlayerEventTrigger,
};
use postretro_scripting_core::group_resolution::resolve_group;
use postretro_sim::respawn_commands::register_respawn_reaction_primitives;

use super::lifecycle_commit_crowd_fixtures::{ARRIVAL, crowd_in_cells, crowded_app};
use super::lifecycle_commit_run_fixtures::{GRUNT, arm_players};
use super::lifecycle_swap::STEPPER_CPU_CAP;
use super::lifecycle_swap_test_fixtures::*;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_test_fixtures::*;
use super::*;
use crate::frame_loop::offscreen_frame::OffscreenFrame;
use crate::input::PhysicalInput;
use crate::scripting_systems::reaction_scheduler::{
    SchedulerRole, register_reaction_control_primitives,
};
use crate::session::occupancy_families::mod_scope_references;
use crate::startup::LoopExit;

/// A slot of the mod's: neither level touches it, and a swap keeps it.
pub(super) const ALARM: &str = "hold.alarm";
/// Where the arrival door's floor centre is, among the crowd.
const LANDMARK: Vec3 = Vec3::new(62.5, 0.0, 0.0);

/// What the reactions that ran said, in order.
#[derive(Clone, Default)]
pub(super) struct Heard(Rc<RefCell<Vec<String>>>);

impl Heard {
    fn note(&self, what: String) {
        self.0.borrow_mut().push(what);
    }

    pub(super) fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

/// What the mod declares for every level.
#[derive(Default)]
pub(super) struct ModSet {
    pub(super) reactions: Vec<NamedReaction>,
    pub(super) crossings: Vec<CrossingDescriptor>,
    pub(super) player_events: Vec<PlayerEventDescriptor>,
}

fn primitive(
    name: &str,
    primitive: &str,
    whom: (Option<GroupKind>, Option<&str>),
) -> NamedReaction {
    NamedReaction {
        name: name.to_string(),
        unnamed: false,
        descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
            primitive: primitive.to_string(),
            target: None,
            kind: whom.0,
            tag: whom.1.map(str::to_string),
            on_complete: None,
            args: serde_json::json!({ "what": name }),
        }),
    }
}

/// A reaction on nothing placed, which says its own name.
pub(super) fn note(name: &str) -> NamedReaction {
    primitive(name, "note", (None, None))
}

/// A reaction a button may fire, which says its own name.
pub(super) fn sound(name: &str) -> NamedReaction {
    primitive(name, "playSound", (None, None))
}

/// A reaction on a group, which says its own name and how many it reached.
pub(super) fn tell(name: &str, kind: GroupKind, tag: Option<&str>) -> NamedReaction {
    primitive(name, "tell", (Some(kind), tag))
}

/// A reaction that fires the spawners holding `tag`.
pub(super) fn spawn_from(name: &str, tag: &str) -> NamedReaction {
    primitive(name, "spawnFromSpawner", (None, Some(tag)))
}

/// A reaction that respawns every player.
pub(super) fn respawn_players(name: &str) -> NamedReaction {
    primitive(name, "respawn", (Some(GroupKind::Player), None))
}

/// `reaction`, and then the one named `event`.
pub(super) fn then(mut reaction: NamedReaction, event: &str) -> NamedReaction {
    let ReactionDescriptor::Primitive(body) = &mut reaction.descriptor else {
        panic!("only a one-verb body carries an `onComplete`");
    };
    body.on_complete = Some(event.to_string());
    reaction
}

fn below(slot: &str, value: f32) -> IrNode {
    IrNode::Lt {
        a: Box::new(IrNode::Input {
            name: slot.to_string(),
            owner: None,
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(value),
        }),
    }
}

/// A player's `slot` falls below `value`.
fn when_below(slot: &str, value: f32, fire: &[&str]) -> PlayerEventDescriptor {
    PlayerEventDescriptor {
        trigger: PlayerEventTrigger::Edge {
            edge: PlayerEventEdge::Becomes,
            condition: below(slot, value),
        },
        fire: fire.iter().map(|name| name.to_string()).collect(),
        levels: Vec::new(),
        authored_index: 0,
    }
}

/// The local player's health falls below 20: seen by an event, and by a
/// crossing.
pub(super) fn when_health_is_low(fire: &[&str]) -> PlayerEventDescriptor {
    when_below("player.health", 20.0, fire)
}

pub(super) fn crossing_low_health(fire: &[&str]) -> CrossingDescriptor {
    CrossingDescriptor {
        slot: Some("player.health".to_string()),
        condition: CrossingCondition::Below { threshold: 0.2 },
        max: 100.0,
        edge: None,
        fire: fire.iter().map(|name| name.to_string()).collect(),
    }
}

/// The alarm goes off, which [`Hold::alarm`] sets: seen by an event, and by a
/// crossing.
pub(super) fn when_the_alarm_goes(fire: &[&str]) -> PlayerEventDescriptor {
    when_below(ALARM, 0.5, fire)
}

pub(super) fn crossing_the_alarm(fire: &[&str]) -> CrossingDescriptor {
    CrossingDescriptor {
        slot: Some(ALARM.to_string()),
        condition: CrossingCondition::Below { threshold: 0.5 },
        max: 1.0,
        edge: None,
        fire: fire.iter().map(|name| name.to_string()).collect(),
    }
}

/// Someone stands on what carries `tag`, or no one does any more.
pub(super) fn crossing_onto(tag: &str, fire: &str) -> CrossingDescriptor {
    crossing_occupants(tag, CrossingCondition::Above { threshold: 0.5 }, fire)
}

pub(super) fn crossing_off(tag: &str, fire: &str) -> CrossingDescriptor {
    crossing_occupants(tag, CrossingCondition::Below { threshold: 0.5 }, fire)
}

fn crossing_occupants(tag: &str, condition: CrossingCondition, fire: &str) -> CrossingDescriptor {
    CrossingDescriptor {
        slot: Some(occupants_slot(tag)),
        condition,
        max: 1.0,
        edge: None,
        fire: vec![fire.to_string()],
    }
}

fn occupants_slot(tag: &str) -> String {
    format!("occupancy.{tag}.occupants")
}

/// A reaction of a level script, which says its own name.
pub(super) fn level_note(name: &str) -> serde_json::Value {
    serde_json::json!({ "name": name, "primitive": "note", "args": { "what": name } })
}

/// The crowd past the door, its level script `script`, its door and whatever
/// `edit` does to it.
pub(super) fn crowd_past_the_door(
    script: &DataScriptSection,
    edit: impl FnOnce(&mut LevelWorld),
) -> LevelWorld {
    let mut world = crowd_in_cells(script);
    place_seams(&mut world, vec![seam(DOOR, SOURCE, LANDMARK, 0.0)]);
    edit(&mut world);
    world
}

struct NoExit;

impl LoopExit for NoExit {
    fn exit(&self) {
        panic!("no frame here ends the session");
    }
}

/// A host in [`SOURCE`], its door open to a level of the crowd's.
pub(super) struct Hold {
    pub(super) app: App,
    heard: Heard,
    /// What each unit of the commit takes by the swap's clock.
    unit_cost: Rc<Cell<Duration>>,
}

impl Hold {
    /// `mod_set` is live from the first level on, and one frame of it has run.
    pub(super) fn before(world: LevelWorld, mod_set: ModSet) -> Self {
        Self::in_source(mod_set, |_| ()).with_beyond(world)
    }

    /// [`Self::before`], and the player holds a gun.
    pub(super) fn armed_before(world: LevelWorld, mod_set: ModSet) -> Self {
        Self::in_source(mod_set, arm_players).with_beyond(world)
    }

    pub(super) fn with_beyond(mut self, world: LevelWorld) -> Self {
        hold_beyond(&mut self.app, world, &[ARRIVAL]);
        self
    }

    /// The level in play, with nothing held past its door. `edit_mod` edits the mod
    /// before its first level.
    pub(super) fn in_source(mod_set: ModSet, edit_mod: impl FnOnce(&App)) -> Self {
        let mut app = crowded_app();
        list_seam_levels(&app);
        let heard = Heard::default();
        let unit_cost = Rc::new(Cell::new(STEPPER_CPU_CAP));
        register_what_reactions_say(&mut app, &heard);
        declare(&mut app, mod_set);
        edit_mod(&app);
        run_source(&mut app);
        // A tick in the doorway would ask for the next level by a loading screen.
        let host = local_pawn(&app);
        place(&app, host, OUTSIDE, 0.0, Vec3::ZERO);
        let mut hold = Self {
            app,
            heard,
            unit_cost,
        };
        hold.play(1);
        hold.heard.take();
        hold
    }

    /// [`Self::before`], and `world` then entered behind a loading screen.
    pub(super) fn loaded(world: LevelWorld, mod_set: ModSet) -> Self {
        let mut hold = Self::in_source(mod_set, |_| ());
        hold.load(world);
        hold
    }

    /// Leave the level in play for `world`, behind a loading screen.
    pub(super) fn load(&mut self, world: LevelWorld) {
        self.app.unload_level();
        install(&mut self.app, DESTINATION, world);
    }

    /// One frame that owes `ticks`: its requests, a stepper frame if a swap is
    /// under way, its ticks and all that follows them. What reactions said.
    pub(super) fn play(&mut self, ticks: u32) -> Vec<String> {
        self.play_seeing(ticks, |_| ()).1
    }

    /// [`Self::play`], and what `see` saw between the stepper and the ticks.
    pub(super) fn play_seeing<T>(
        &mut self,
        ticks: u32,
        see: impl FnOnce(&Self) -> T,
    ) -> (T, Vec<String>) {
        let mut frame = OffscreenFrame::owing(&mut self.app, ticks);
        let seen = see(self);
        frame.play(&mut self.app, &NoExit);
        (seen, self.heard.take())
    }

    /// The swap frame, with `ticks`. Each stepper frame after it runs one unit
    /// of the commit.
    pub(super) fn swap(&mut self, ticks: u32) -> Vec<String> {
        let cost = Rc::clone(&self.unit_cost);
        pace(&mut self.app, move |_| cost.get());
        let mut frame = OffscreenFrame::owing(&mut self.app, ticks);
        let host = local_pawn(&self.app);
        place(&self.app, host, INSIDE, 0.3, Vec3::new(2.0, 0.0, -1.0));
        assert!(self.app.swap_through_seam(DOOR));
        frame.play(&mut self.app, &NoExit);
        assert!(self.held());
        self.heard.take()
    }

    /// What is left of the commit: a frame of no tick for all but the last
    /// part, then the stepper's last frame, with `ticks`.
    pub(super) fn finish(&mut self, ticks: u32) -> Vec<String> {
        assert!(self.held());
        self.unit_cost.set(Duration::ZERO);
        let mut heard = self.play(0);
        assert!(self.held(), "the last part has a frame of its own");
        heard.extend(self.play(ticks));
        assert!(self.app.swap_under_way().is_none());
        assert!(!self.held());
        heard
    }

    pub(super) fn held(&self) -> bool {
        script_ctx(&self.app).registry.borrow().is_level_held()
    }

    pub(super) fn alarm(&self, on: bool) {
        let ctx = script_ctx(&self.app);
        let mut slots = ctx.slot_table.borrow_mut();
        let value = SlotValue::Number(if on { 0.0 } else { 1.0 });
        slots.get_mut(ALARM).unwrap().write_value(Some(value));
    }

    /// How many players stand on what carries `tag`, as scripts read it.
    pub(super) fn occupants(&self, tag: &str) -> SlotValue {
        let ctx = script_ctx(&self.app);
        let slots = ctx.slot_table.borrow();
        let slot = slots.get(&occupants_slot(tag)).unwrap();
        slot.value.clone().unwrap()
    }

    /// `count` players stand on it, until a tick counts them itself.
    pub(super) fn occupy(&self, tag: &str, count: f32) {
        let ctx = script_ctx(&self.app);
        let mut slots = ctx.slot_table.borrow_mut();
        let slot = slots.get_mut(&occupants_slot(tag)).unwrap();
        slot.write_value(Some(SlotValue::Number(count)));
    }

    /// Off, a frame, and on again: a new going-off for the next tick to see.
    pub(super) fn alarm_anew(&mut self) -> Vec<String> {
        self.alarm(false);
        let heard = self.play(1);
        self.alarm(true);
        heard
    }

    /// The player looks along +z and holds `input` from the next frame on.
    pub(super) fn hold_facing_z(&mut self, input: PhysicalInput) {
        (self.app.camera.yaw, self.app.camera.pitch) = (std::f32::consts::PI, 0.0);
        let system = &mut self.app.session.as_mut().unwrap().input_system;
        match input {
            PhysicalInput::Key(key) => system.handle_keyboard_event(key, true),
            PhysicalInput::MouseButton(button) => system.handle_mouse_button(button, true),
            _ => panic!("a key or a mouse button"),
        }
    }

    /// Where along x the NPCs `npcs({ tag })` lists stand, in its order.
    pub(super) fn npcs(&self, tag: &str) -> Vec<f32> {
        let ctx = script_ctx(&self.app);
        let registry = ctx.registry.borrow();
        let group = GroupTarget {
            kind: GroupKind::Npc,
            tag: Some(tag.to_string()),
        };
        resolve_group(&registry, &group)
            .into_iter()
            .map(|id| registry.get_component::<Transform>(id).unwrap().position.x)
            .collect()
    }

    /// How many of `class` stand in the level.
    pub(super) fn count(&self, class: &str) -> usize {
        let ctx = script_ctx(&self.app);
        let registry = ctx.registry.borrow();
        registry
            .iter_with_kind(ComponentKind::DescriptorProvenance)
            .filter(|(id, _)| class_of(&registry, *id) == class)
            .count()
    }
}

fn class_of(registry: &postretro_entities::EntityRegistry, id: EntityId) -> &str {
    let provenance = registry.get_component::<DescriptorProvenance>(id).unwrap();
    &provenance.canonical_name
}

/// `note` and `playSound` say their `what`; `tell` says it with how many it reached.
pub(super) fn register_what_reactions_say(app: &mut App, heard: &Heard) {
    let what = |args: &serde_json::Value| args["what"].as_str().unwrap().to_string();
    let scripting = &mut app.session.as_mut().unwrap().scripting;
    for primitive in ["note", "playSound"] {
        let noted = heard.clone();
        scripting
            .system_registry
            .register(primitive, move |args, _| {
                noted.note(what(args));
                Ok(())
            });
    }
    let told = heard.clone();
    scripting
        .reaction_registry
        .register("tell", move |_, targets, args| {
            told.note(format!("{} {}", what(args), targets.len()));
            Ok(())
        });
    let ctx = scripting.script_ctx.clone();
    register_respawn_reaction_primitives(&mut scripting.reaction_registry, ctx);
    let scheduler = scripting.scheduler.clone();
    // Without a role it parks no wait.
    scheduler.set_role(SchedulerRole::Host);
    register_reaction_control_primitives(&mut scripting.sequence_registry, scheduler);
}

/// The mod: `mod_set`, a slot of its own, and health for a player and a grunt.
pub(super) fn declare(app: &mut App, mod_set: ModSet) {
    let ctx = script_ctx(app);
    let mut data = ctx.data_registry.borrow_mut();
    data.replace_global_reactions(
        mod_set
            .reactions
            .into_iter()
            .map(|reaction| ScopedReaction {
                reaction,
                levels: Vec::new(),
            })
            .collect(),
    );
    data.replace_global_crossings(
        mod_set
            .crossings
            .into_iter()
            .map(|crossing| ScopedCrossing {
                crossing,
                levels: Vec::new(),
            })
            .collect(),
    );
    data.replace_global_player_events(mod_set.player_events);
    for descriptor in &mut data.entities {
        if matches!(descriptor.canonical_name.as_deref(), Some("player" | GRUNT)) {
            descriptor.health = Some(HealthDescriptor {
                max: 100.0,
                ..Default::default()
            });
        }
    }
    drop(data);
    let schema = SlotSchema {
        slot_type: SlotType::Number,
        default: Some(SlotValue::Number(1.0)),
        range: None,
        persist: false,
        readonly: false,
        ownership: SlotOwnership::Mod,
        network: ReplicationScope::None,
        per_owner: false,
        accumulate: None,
    };
    let mut slots = ctx.slot_table.borrow_mut();
    slots
        .insert(ALARM.to_string(), SlotRecord::new(schema))
        .unwrap();
    drop(slots);
    let references = mod_scope_references(&ctx, []);
    let families = &mut app.session.as_mut().unwrap().occupancy_families;
    families.commit_mod(&references, &mut ctx.slot_table.borrow_mut());
}
