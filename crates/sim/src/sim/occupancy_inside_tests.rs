//! What a trigger's own sale reads of `occupancy.<tag>.inside` as it fires: who
//! is inside every volume of the tick, its own among them, in any map order.
//! See: context/lib/scripting.md §5 (Occupancy)

use std::collections::{HashMap, HashSet};

use glam::Vec3;
use postretro_entities::{
    AmmoReserve, EntityId, ScriptCtx, SettlementWarnings, Transform, TriggerActivation,
    TriggerCommand, TriggerFireMode, TriggerVolumeComponent,
};
use postretro_foundation::defense::HandleRef;
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
use postretro_foundation::{AuthoredHandle, Credits, GiveDescriptor, Seat};

use super::defense_parameter_tests::{input, lit};
use super::settlement::{Accept, Lot, Offer, Refusal, SettlementWorld, settle};
use crate::scripting_systems::trigger_volume_bridge::TriggerVolumeBridge;
use crate::trigger_system::{
    AuthoritativePlayer, PlayerId, TriggerDispatchInputs, TriggerEventEdge, TriggerSystem,
    TriggerTickInputs,
};

const OUTSIDE: Vec3 = Vec3::new(20.0, 0.0, 0.0);
/// A plate's volume, and the one it lies in.
const PLATE: f32 = 1.0;
const ROOM: f32 = 4.0;

/// One player, and volumes that each sell a shell on every edge they fire.
struct Counter {
    ctx: ScriptCtx,
    bridge: TriggerVolumeBridge,
    system: TriggerSystem,
    player: EntityId,
    warnings: SettlementWarnings,
}

impl Counter {
    /// `volumes` in map order: the tag and half extent of each.
    fn of(volumes: &[(&str, f32)]) -> Self {
        let ctx = ScriptCtx::new();
        let mut bridge = TriggerVolumeBridge::new();
        let player = {
            let mut registry = ctx.registry.borrow_mut();
            registry.set_resource_vocabulary(
                ResourceVocabulary {
                    resources: vec![ResourceDeclaration {
                        name: "shells".to_string(),
                        max: lit(50.0),
                        refill: None,
                    }],
                }
                .into(),
            );
            for &(tag, half_extent) in volumes {
                let volume = registry.spawn(Transform::default());
                registry.set_tags(volume, vec![tag.to_string()]).unwrap();
                let mut trigger = TriggerVolumeComponent::new(
                    TriggerActivation::Touch,
                    String::new(),
                    tag.to_string(),
                    String::new(),
                    TriggerCommand::Start,
                    TriggerFireMode::Multiple,
                    0.0,
                    true,
                );
                trigger.on_exit = tag.to_string();
                registry.set_component(volume, trigger).unwrap();
                let half_extent = Vec3::splat(half_extent);
                bridge.insert_for_test(volume, -half_extent, half_extent);
            }
            let player = registry.spawn(Transform {
                position: OUTSIDE,
                ..Transform::default()
            });
            registry
                .set_component(player, super::tests::trigger_movement())
                .unwrap();
            let mut reserve = AmmoReserve::from_vocabulary(registry.resources());
            reserve.set_exact("shells", 0);
            registry.set_component(player, reserve).unwrap();
            registry.bind_pawn_seat(player, Seat(0));
            player
        };
        Self {
            ctx,
            bridge,
            system: TriggerSystem::default(),
            player,
            warnings: SettlementWarnings::default(),
        }
    }

    fn shells(&self) -> u32 {
        let registry = self.ctx.registry.borrow();
        let reserve = registry.get_component::<AmmoReserve>(self.player).unwrap();
        reserve.available("shells")
    }

    /// A tick of the trigger stage with the player at `position`: each edge
    /// `seller` fired, and what came of its sale to whoever is inside `inside`.
    fn tick(
        &mut self,
        position: Vec3,
        seller: &str,
        inside: &str,
    ) -> Vec<(TriggerEventEdge, Result<(), Refusal>)> {
        let Self {
            ctx,
            bridge,
            system,
            player,
            warnings,
        } = self;
        let registry = &mut *ctx.registry.borrow_mut();
        let at = Transform {
            position,
            ..Transform::default()
        };
        registry.set_component(*player, at).unwrap();
        let id = PlayerId::Local(*player);
        let players = [AuthoritativePlayer { id, pawn: *player }];
        let when = input(&format!("occupancy.{inside}.inside"));
        let gives = [GiveDescriptor::Resource {
            resource: AuthoredHandle::from_handle(&HandleRef::Resource {
                name: "shells".to_string(),
            }),
            amount: lit(1.0),
        }];
        let mut sales = Vec::new();
        system.run_authoritative_tick_with_dispatch(
            registry,
            bridge,
            TriggerTickInputs {
                players: &players,
                use_pressed: &HashMap::new(),
                tick_dt: 1.0 / 60.0,
            },
            TriggerDispatchInputs {
                alive_players: &HashSet::from([id]),
                bound_edges: &HashSet::new(),
            },
            |event, _, _, registry| {
                if event.fire.event_name != seller {
                    return;
                }
                let offer = Offer {
                    name: "shell",
                    when: Some(&when),
                    accept: Accept::WhenItHelps,
                    cost: &[],
                    lot: Lot::Listed(&gives),
                    credits: Credits::Taker,
                    payer: *player,
                    players: &[*player],
                };
                let mut world = SettlementWorld {
                    registry,
                    descriptors: &[],
                    scripts: Some(ctx),
                    warnings,
                };
                let sale = settle(&mut world, &offer).map(|_| ());
                sales.push((event.edge, sale));
            },
        );
        sales
    }
}

const SOLD: [(TriggerEventEdge, Result<(), Refusal>); 1] = [(TriggerEventEdge::Enter, Ok(()))];
const REFUSED: [(TriggerEventEdge, Result<(), Refusal>); 1] =
    [(TriggerEventEdge::Exit, Err(Refusal::Condition))];

/// Production change this catches: a trigger that fires before its own volume
/// counts the player in or out, or before one later in the map does.
#[test]
fn p24_step_on_off_same_tick_and_p28_nested_brushes_either_map_order() {
    // The plate that sells is the one the sale asks about.
    let mut counter = Counter::of(&[("plate", PLATE)]);
    for visit in 1..=3 {
        assert_eq!(counter.tick(Vec3::ZERO, "plate", "plate"), SOLD);
        assert_eq!(counter.shells(), visit, "stepping on sells");
        assert_eq!(counter.tick(Vec3::ZERO, "plate", "plate"), [], "standing");
        assert_eq!(counter.tick(OUTSIDE, "plate", "plate"), REFUSED);
        assert_eq!(counter.shells(), visit, "stepping off sells nothing");
    }

    // The plate lies in the room the sale asks about, and the player comes into
    // both, and leaves both, on one tick.
    for volumes in [
        [("plate", PLATE), ("shop", ROOM)],
        [("shop", ROOM), ("plate", PLATE)],
    ] {
        let mut counter = Counter::of(&volumes);
        for visit in 1..=3 {
            let first = volumes[0].0;
            assert_eq!(counter.tick(Vec3::ZERO, "plate", "shop"), SOLD, "{first}");
            assert_eq!(counter.shells(), visit, "`{first}` is first in the map");
            assert_eq!(counter.tick(OUTSIDE, "plate", "shop"), REFUSED, "{first}");
            assert_eq!(counter.shells(), visit, "`{first}` is first in the map");
        }
        // Off the plate and still in the room.
        assert_eq!(counter.tick(Vec3::ZERO, "plate", "shop"), SOLD);
        let in_the_room = Vec3::new(2.5, 0.0, 0.0);
        assert_eq!(
            counter.tick(in_the_room, "plate", "shop"),
            [(TriggerEventEdge::Exit, Ok(()))]
        );
    }
}
