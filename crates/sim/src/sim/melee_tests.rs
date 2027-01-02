// A host player's melee weapon through whole authoritative ticks: which strike
// each press begins, and on which tick.
// See: context/lib/entity_model.md §Components (Weapon activations, Attack modes)

use std::sync::Arc;

use glam::Vec3;
use postretro_entities::components::health::{HealthComponent, Hitbox};
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::registry::EntityId;
use postretro_entities::{
    EntityTypeDescriptor, InventoryDescriptor, QuickMeleeChoice, ScriptCtx, TouchMode,
    TouchableDescriptor, Transform,
};
use postretro_foundation::{
    ActivationLane, ActivationRelease, ActivationToken, Seat, WeaponSpeedDescriptor,
};
use serde_json::{Value, json};

use super::strike_timings::install_strike_timings;
use super::teleport_tick_tests::trigger_movement_descriptor;
use super::weapon_speeds::WeaponSpeeds;
use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, placement,
};
use crate::scripting::builtins::net_descriptor::spawn_net_slot_pawn;

mod charge;
mod clips;
mod combo;
mod cuts;
mod early_press;
mod quick;
mod shown_swing;
mod speed;
mod values;

const DT: f32 = 1.0 / 60.0;
const HEALTH: f32 = 1000.0;
const BLADE: usize = 0;
const GUN: usize = 1;

fn slash() -> Value {
    json!({
        "kind": "strike", "name": "slash", "arc": 100, "swingMs": 400,
        "window": { "startMs": 120, "endMs": 200 }, "chain": { "startMs": 260, "endMs": 650 },
    })
}

fn overhead() -> Value {
    json!({
        "kind": "strike", "name": "overhead", "arc": 50, "reach": 2.6, "damage": 55,
        "swingMs": 600, "window": { "startMs": 250, "endMs": 330 },
    })
}

fn rising() -> Value {
    json!({
        "kind": "strike", "name": "rising", "arc": 60, "swingMs": 350,
        "window": { "startMs": 90, "endMs": 170 },
    })
}

/// At speed 1 a slash sweeps on ticks 7 to 12 of its swing, and a press on
/// ticks 15 to 39 continues it. The combo recovers 42 ticks after each start.
const WINDOW: std::ops::RangeInclusive<u32> = 7..=12;
const OPENS: u32 = 15;
const LAST: u32 = 39;
const RECOVERY: u32 = 42;
/// The press buffer: 150 ms.
const BUFFER: u32 = 9;

/// Two stances and a three-strike combo, alt-fire cycling the stance.
fn blade() -> Value {
    json!({
        "damage": 30, "range": 2.2, "resolution": "melee",
        "primary": {
            "trigger": "press", "recoveryMs": 700, "steps": [slash(), slash(), overhead()],
        },
        "secondaryRoute": { "route": "cycle" },
        "modes": [
            { "name": "high" },
            { "name": "low", "primary": {
                "trigger": "press", "recoveryMs": 500, "steps": [rising()],
            } },
        ],
        "lowerMs": 0, "raiseMs": 0,
    })
}

/// The blade with `secondary` on alt-fire, and no stances.
fn two_actions(secondary: Value) -> Value {
    blade_with(|blade| {
        blade["secondary"] = secondary;
        let fields = blade.as_object_mut().unwrap();
        fields.remove("modes");
        fields.remove("secondaryRoute");
    })
}

/// `blade` with `edit` made to it.
fn blade_with(edit: impl FnOnce(&mut Value)) -> Value {
    let mut blade = blade();
    edit(&mut blade);
    blade
}

fn gun() -> Value {
    json!({
        "damage": 5, "range": 20, "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 700, "steps": [{ "kind": "shot" }] },
        "lowerMs": 0, "raiseMs": 0,
    })
}

fn weapon_type(name: &str, weapon: Value) -> EntityTypeDescriptor {
    let mut descriptor = behavior_enemy_descriptor(name);
    descriptor.mesh = None;
    descriptor.behavior = None;
    descriptor.touchable = Some(TouchableDescriptor {
        mode: TouchMode::Press,
        radius: 1.0,
        ..TouchableDescriptor::default()
    });
    let weapon: postretro_entities::WeaponDescriptor =
        serde_json::from_value(weapon).expect("the weapon parses");
    descriptor.weapon = Some(weapon.validate().expect("the weapon validates"));
    descriptor
}

/// What the player's devices hold down on one tick, and what they ask for once.
#[derive(Clone, Copy, Default)]
struct Hands {
    primary: bool,
    secondary: bool,
    quick: bool,
    reload: bool,
    next_mode: u8,
    select: Option<usize>,
    drop: bool,
}

const OPEN: Hands = Hands {
    primary: false,
    secondary: false,
    quick: false,
    reload: false,
    next_mode: 0,
    select: None,
    drop: false,
};
const PRESS: Hands = Hands {
    primary: true,
    ..OPEN
};

/// One start: the tick, the strike's place in its action, and its name.
type Start = (u32, u8, String);

/// Single player: a pawn on a floor with a blade in slot 0 and a gun in slot 1.
struct Host {
    ctx: ScriptCtx,
    pawn: EntityId,
    weapons: [EntityId; 2],
    /// The quick-melee weapon, with the tick and strike of each of its starts.
    quick: Option<EntityId>,
    quick_starts: Vec<(u32, String)>,
    block_during_reload: bool,
    touch: TouchSystem,
    /// Ticks run, which is also the next tick's client tick.
    tick: u32,
    held: Hands,
    starts: Vec<Start>,
}

impl Host {
    fn new(blade: Value) -> Self {
        Self::with_speed(blade, None)
    }

    fn with_speed(blade: Value, weapon_speed: Option<WeaponSpeedDescriptor>) -> Self {
        Self::armed(blade, None, weapon_speed)
    }

    /// `hand` in slot 0, and `knife`, if any, as the quick-melee weapon.
    fn armed(
        hand: Value,
        knife: Option<Value>,
        weapon_speed: Option<WeaponSpeedDescriptor>,
    ) -> Self {
        Self::of_mod(hand, knife, weapon_speed, |_| {})
    }

    /// [`Self::armed`], in a mod whose entities `edit` changed before the player
    /// spawned.
    fn of_mod(
        hand: Value,
        knife: Option<Value>,
        weapon_speed: Option<WeaponSpeedDescriptor>,
        edit: impl FnOnce(&mut Vec<EntityTypeDescriptor>),
    ) -> Self {
        let mut player = behavior_enemy_descriptor("player");
        player.mesh = None;
        player.behavior = None;
        player.movement = Some(trigger_movement_descriptor());
        player.weapon_speed = weapon_speed;
        player.inventory = Some(InventoryDescriptor {
            quick_melee: knife.as_ref().map_or(QuickMeleeChoice::Off, |_| {
                QuickMeleeChoice::Weapon("knife".to_string())
            }),
            loadout: vec!["blade".to_string(), "gun".to_string()],
            slots: None,
            when_full: Default::default(),
        });
        let ctx = ScriptCtx::new();
        {
            let mut data = ctx.data_registry.borrow_mut();
            let knife = knife.map(|knife| weapon_type("knife", knife));
            let mut entities = vec![
                player,
                weapon_type("blade", hand),
                weapon_type("gun", gun()),
            ];
            entities.extend(knife);
            edit(&mut entities);
            for descriptor in entities {
                data.upsert_entity_type(descriptor);
            }
        }
        WeaponSpeeds::install(&ctx);
        install_strike_timings(&ctx, None);
        let descriptors = ctx.data_registry.borrow().entities.clone();
        let pawn = spawn_net_slot_pawn(
            &placement("player_spawn", &[]),
            &descriptors,
            &mut ctx.registry.borrow_mut(),
            None,
        )
        .unwrap();
        let (weapons, quick) = {
            let mut registry = ctx.registry.borrow_mut();
            registry.bind_pawn_seat(pawn, Seat(0));
            registry.mark_local_player_pawn(pawn).unwrap();
            let mut transform = *registry.get_component::<Transform>(pawn).unwrap();
            transform.position = Vec3::Y * 1.2;
            registry.set_component(pawn, transform).unwrap();
            let inventory = registry.get_component::<Inventory>(pawn).unwrap();
            let slots = inventory.wieldables;
            (
                [slots[BLADE].unwrap(), slots[GUN].unwrap()],
                inventory.quick_melee(),
            )
        };
        Self {
            ctx,
            pawn,
            weapons,
            quick,
            quick_starts: Vec::new(),
            block_during_reload: false,
            touch: TouchSystem::default(),
            tick: 0,
            held: OPEN,
            starts: Vec::new(),
        }
    }

    fn weapon(&self, slot: usize) -> WeaponComponent {
        let registry = self.ctx.registry.borrow();
        registry
            .get_component::<WeaponComponent>(self.weapons[slot])
            .unwrap()
            .clone()
    }

    /// The controller's command: a fresh press asks for a start, and letting go
    /// of the trigger of a live execution releases it, as the input layer does.
    fn command(&self, hands: Hands) -> SimCommand {
        let mut command = super::tests::sim_command(false, false);
        command.input_tick = self.tick;
        let button = |now: bool, before: bool| crate::weapon::FireButtonState {
            pressed: now && !before,
            active: now,
        };
        command.fire_button = button(hands.primary, self.held.primary);
        command.secondary_button = button(hands.secondary, self.held.secondary);
        command.quick_button = button(hands.quick, self.held.quick);
        command.reload = hands.reload;
        let pressed = if command.quick_button.pressed {
            Some(ActivationLane::Quick)
        } else if command.secondary_button.pressed {
            Some(ActivationLane::Secondary)
        } else {
            command
                .fire_button
                .pressed
                .then_some(ActivationLane::Primary)
        };
        command.activation.initiation = pressed.map(|lane| ActivationToken {
            start_tick: self.tick,
            lane,
        });
        let live = {
            let registry = self.ctx.registry.borrow();
            let weapons = [Some(self.weapons[BLADE]), self.quick];
            weapons.into_iter().flatten().find_map(|weapon| {
                let weapon = registry.get_component::<WeaponComponent>(weapon).ok()?;
                Some(weapon.state.activation_cursor()?.token)
            })
        };
        command.activation.release = live
            .filter(|token| match token.lane {
                ActivationLane::Primary => self.held.primary && !hands.primary,
                ActivationLane::Secondary => self.held.secondary && !hands.secondary,
                ActivationLane::Quick => self.held.quick && !hands.quick,
            })
            .map(|token| ActivationRelease {
                token,
                release_tick: self.tick,
            });
        command.attack_mode_selector.next = hands.next_mode;
        command.select_slot = hands.select;
        command.drop_pressed = hands.drop;
        command
    }

    fn step(&mut self, hands: Hands) {
        let command = self.command(hands);
        let descriptors = self.ctx.data_registry.borrow().entities.clone();
        let aim_origin = self.position() + Vec3::Y * 0.5;
        let drop_pressed = HashMap::from([(PlayerId::Local(self.pawn), hands.drop)]);
        simulate_tick_with_presentation_aim(
            self.ctx.registry.clone(),
            &CollisionWorld::from_triangles_for_test(
                vec![
                    Vec3::new(-200.0, 0.0, -200.0),
                    Vec3::new(200.0, 0.0, -200.0),
                    Vec3::new(200.0, 0.0, 200.0),
                    Vec3::new(-200.0, 0.0, 200.0),
                ],
                vec![[0, 2, 1], [0, 3, 2]],
            ),
            &HitZoneStore::new(),
            None,
            EnvironmentView::level_only(0.0),
            self.block_during_reload,
            0.0,
            (0.0, 0.0),
            &mut ProgressTracker::new(),
            |_: &mut EntityRegistry, _, _: AiStep<'_>, _: &mut SimAiHost<'_>| AiTickResult {
                events: Vec::new(),
                projectile_spawns: Vec::new(),
            },
            &[],
            &mut MoverTickStateTable::default(),
            &[],
            &command,
            |_| PostMovementCommand {
                aim_origin,
                aim_direction: Vec3::NEG_Z,
            },
            DT,
            &mut self.touch,
            &mut assist::AssistState::default(),
            &descriptors,
            0,
            &FactionRegistry::default(),
            &RefCell::new(FactionSentimentState::default()),
            &Default::default(),
            None,
            &crate::sim::touch::TouchPresses {
                drop_pressed,
                ..Default::default()
            },
            None,
            |_, _, _| {},
            |_| {},
            TimingGate::OFF,
        );
        self.note_start();
        self.held = hands;
        self.tick += 1;
    }

    fn note_start(&mut self) {
        let weapon = self.weapon(BLADE);
        if let Some(cursor) = weapon.state.activation_cursor()
            && cursor.token.start_tick == self.tick
            && let Some(strike) = cursor.strike
        {
            let index = strike.index;
            let program = weapon
                .activation_programs
                .lane(cursor.mode, cursor.token.lane)
                .unwrap();
            let name = program.strikes[usize::from(index)].name.to_string();
            self.starts.push((self.tick, index, name));
        }
        self.note_quick_start();
    }

    /// Run through tick `last`, the hands holding what `hands` says for each.
    fn play(&mut self, last: u32, hands: impl Fn(u32) -> Hands) {
        while self.tick <= last {
            self.step(hands(self.tick));
        }
    }

    /// Run through tick `last`, tapping the attack on each of `presses`.
    fn tap(&mut self, last: u32, presses: &[u32]) {
        self.play(
            last,
            |tick| {
                if presses.contains(&tick) { PRESS } else { OPEN }
            },
        );
    }

    /// `(tick, place in the action)` of each start so far.
    fn started(&self) -> Vec<(u32, u8)> {
        self.starts
            .iter()
            .map(|(tick, at, _)| (*tick, *at))
            .collect()
    }

    fn position(&self) -> Vec3 {
        let registry = self.ctx.registry.borrow();
        registry
            .get_component::<Transform>(self.pawn)
            .unwrap()
            .position
    }

    /// A body with its near side `ahead` metres from the pawn's middle, in line
    /// with the aim.
    fn body(&self, ahead: f32) -> EntityId {
        let half = 0.25;
        let mut registry = self.ctx.registry.borrow_mut();
        let pawn = *registry.get_component::<Transform>(self.pawn).unwrap();
        let body = registry.spawn(Transform {
            position: pawn.position + Vec3::NEG_Z * (ahead + half),
            ..Transform::default()
        });
        registry
            .set_component(
                body,
                HealthComponent {
                    max: HEALTH,
                    current: HEALTH,
                    hitbox: Some(Hitbox {
                        half_extents: Vec3::splat(half),
                        offset: Vec3::ZERO,
                    }),
                    death_handled: false,
                    pending_kill_credit: None,
                    zone_multipliers: Default::default(),
                    contributor_ledger: Default::default(),
                },
            )
            .unwrap();
        body
    }

    fn damage(&self, body: EntityId) -> f32 {
        let registry = self.ctx.registry.borrow();
        HEALTH
            - registry
                .get_component::<HealthComponent>(body)
                .unwrap()
                .current
    }

    /// Run through tick `last` and list the ticks that swept: a fresh body
    /// stands in reach on each, so only a sweep hurts it.
    fn sweeps(&mut self, last: u32, hands: impl Fn(u32) -> Hands) -> Vec<u32> {
        let mut swept = Vec::new();
        while self.tick <= last {
            let body = self.body(1.0);
            let tick = self.tick;
            self.step(hands(tick));
            if self.damage(body) > 0.0 {
                swept.push(tick);
            }
            self.ctx.registry.borrow_mut().despawn(body).unwrap();
        }
        swept
    }
}

/// Taps the attack on `presses` and alt-fire, which cycles the stance, on `alts`.
fn taps<'a>(presses: &'a [u32], alts: &'a [u32]) -> impl Fn(u32) -> Hands + 'a {
    |tick| Hands {
        primary: presses.contains(&tick),
        secondary: alts.contains(&tick),
        ..OPEN
    }
}
