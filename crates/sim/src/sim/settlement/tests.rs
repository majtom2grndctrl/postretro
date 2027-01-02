//! Shared fixture for offers settled against a live registry and slot table.

mod transaction_ask_tests;
mod transaction_cost_rounding_tests;
mod transaction_cost_tests;
mod transaction_life_gate_tests;
mod transaction_live_limit_tests;
mod transaction_multi_give_tests;
mod transaction_net_gain_tests;
mod transaction_ordering_tests;
mod transaction_preread_tests;
mod transaction_shared_and_everyone_tests;
mod transaction_weapon_tests;

use postretro_entities::components::defense_layers::DefenseLayersComponent;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::data_descriptors::{InventoryDescriptor, TouchableDescriptor};
use postretro_entities::slot_table::{
    NumericRange, ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_entities::{
    AmmoReserve, DescriptorProvenance, EntityId, SaleAttempt, SaleOf, ScriptCtx, Transform,
};
use postretro_foundation::defense::{DefenseVocabulary, HandleRef};
use postretro_foundation::resources::{
    ResourceDeclaration, ResourceRefillDeclaration, ResourceVocabulary,
};
use postretro_foundation::transactions::{TransactionDescriptor, TransactionVocabulary};
use postretro_foundation::{
    AuthoredHandle, Credits, GiveDescriptor, IrNode, NumberOrIr, QuickMeleeChoice, Seat,
};

use super::*;
use crate::sim::defense_parameter_tests::{constant, expr, health, input, layer, lit, mul};
use crate::sim::defense_parameters::DefenseParameters;
use crate::sim::inventory_slots_tests::{empty_desc, provenance, weapon_desc};
use crate::transactions::transact;

fn add(a: IrNode, b: IrNode) -> IrNode {
    IrNode::Add {
        a: Box::new(a),
        b: Box::new(b),
    }
}

fn health_give(amount: f32) -> GiveDescriptor {
    GiveDescriptor::Health {
        amount: lit(amount),
    }
}

fn resource(name: &str, amount: NumberOrIr) -> GiveDescriptor {
    GiveDescriptor::Resource {
        resource: AuthoredHandle::from_handle(&HandleRef::Resource {
            name: name.to_string(),
        }),
        amount,
    }
}

fn shells(amount: f32) -> GiveDescriptor {
    resource("shells", lit(amount))
}

fn cash(amount: f32) -> GiveDescriptor {
    resource("cash", lit(amount))
}

fn armor(amount: f32) -> GiveDescriptor {
    GiveDescriptor::Layer {
        layer: AuthoredHandle::from_handle(&HandleRef::DefenseLayer {
            name: "shield".to_string(),
        }),
        amount: lit(amount),
    }
}

fn slot(name: &str, amount: NumberOrIr) -> GiveDescriptor {
    GiveDescriptor::Slot {
        slot: name.to_string(),
        amount,
    }
}

fn weapon(name: &str) -> GiveDescriptor {
    GiveDescriptor::Weapon {
        weapon: name.to_string(),
    }
}

/// What one player holds, to compare and to read.
#[derive(Debug, Clone, PartialEq)]
struct Holdings {
    health: f32,
    armor: f32,
    shells: u32,
    cash: u32,
    weapons: Vec<String>,
}

struct Sale<'a> {
    cost: &'a [GiveDescriptor],
    gives: &'a [GiveDescriptor],
    when: Option<IrNode>,
    credits: Credits,
}

impl<'a> Sale<'a> {
    fn of(cost: &'a [GiveDescriptor], gives: &'a [GiveDescriptor]) -> Self {
        Self {
            cost,
            gives,
            when: None,
            credits: Credits::Taker,
        }
    }

    fn for_everyone(cost: &'a [GiveDescriptor], gives: &'a [GiveDescriptor]) -> Self {
        Self {
            credits: Credits::Everyone,
            ..Self::of(cost, gives)
        }
    }
}

/// Players with 100 health and 25 more per `skills.vigor`, 100 armor, two
/// weapon slots and one more per `skills.pockets`, and 50 shells at most, 10
/// more per `skills.belt`.
struct Shop {
    ctx: ScriptCtx,
    players: Vec<EntityId>,
}

impl Shop {
    fn with_players(count: u8) -> Self {
        let ctx = ScriptCtx::new();
        for (name, default, max, per_owner) in [
            ("skills.vigor", 0.0, 5.0, true),
            ("skills.belt", 0.0, 3.0, true),
            ("skills.pockets", 0.0, 3.0, true),
            ("skills.xp", 0.0, 1000.0, true),
            ("team.pool", 300.0, 500.0, false),
            ("vault.stock", 1.0, 3.0, false),
        ] {
            let record = SlotRecord::new(SlotSchema {
                slot_type: SlotType::Number,
                default: Some(SlotValue::Number(default)),
                range: Some(NumericRange { min: 0.0, max }),
                persist: false,
                readonly: false,
                ownership: SlotOwnership::Mod,
                network: if per_owner {
                    ReplicationScope::OwnerPrivatePlayer
                } else {
                    ReplicationScope::SharedGlobal
                },
                per_owner,
                accumulate: None,
            });
            ctx.slot_table
                .borrow_mut()
                .insert(name.to_string(), record)
                .unwrap();
        }

        let grows = |base: f32, step: f32, by: &str| {
            expr(add(constant(base), mul(input(by), constant(step))))
        };
        let mut body = health(vec![layer(lit(100.0))]);
        body.max_expr = match grows(100.0, 25.0, "skills.vigor") {
            NumberOrIr::Ir(node) => Some(node),
            NumberOrIr::Literal(_) => None,
        };
        let mut player = empty_desc("player");
        player.movement = Some(crate::sim::teleport_tick_tests::trigger_movement_descriptor());
        player.health = Some(body.clone());
        player.inventory = Some(InventoryDescriptor {
            loadout: Vec::new(),
            quick_melee: QuickMeleeChoice::Off,
            slots: Some(grows(2.0, 1.0, "skills.pockets")),
            when_full: Default::default(),
        });
        let mut shotgun = weapon_desc("shotgun");
        shotgun.touchable = Some(TouchableDescriptor {
            if_owned: Some(vec![shells(8.0)]),
            ..TouchableDescriptor::default()
        });
        let descriptors = vec![
            player,
            shotgun,
            weapon_desc("rifle"),
            weapon_desc("launcher"),
        ];
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(descriptors);
        {
            let mut registry = ctx.registry.borrow_mut();
            registry.set_defense_vocabulary(
                DefenseVocabulary {
                    layers: vec!["shield".to_string()],
                    ..DefenseVocabulary::default()
                }
                .into(),
            );
            registry.set_resource_vocabulary(
                ResourceVocabulary {
                    resources: vec![
                        ResourceDeclaration {
                            name: "shells".to_string(),
                            max: grows(50.0, 10.0, "skills.belt"),
                            refill: None,
                        },
                        ResourceDeclaration {
                            name: "cash".to_string(),
                            max: lit(500.0),
                            refill: Some(ResourceRefillDeclaration {
                                per_second: lit(1.0),
                                delay_ms: lit(600.0),
                            }),
                        },
                    ],
                }
                .into(),
            );
        }
        DefenseParameters::install(&ctx);

        let mut shop = Shop {
            ctx,
            players: Vec::new(),
        };
        for seat in 0..count {
            let mut registry = shop.ctx.registry.borrow_mut();
            let pawn = registry.spawn(Transform::default());
            registry
                .set_component(pawn, crate::sim::tests::trigger_movement())
                .unwrap();
            registry.set_component(pawn, provenance("player")).unwrap();
            registry
                .set_component(pawn, HealthComponent::from_descriptor(&body))
                .unwrap();
            let mut layers = DefenseLayersComponent::from_descriptor(&body).unwrap();
            layers.descriptor = Some("player".to_string());
            registry.set_component(pawn, layers).unwrap();
            registry
                .set_component(
                    pawn,
                    Inventory {
                        max_slots: 2,
                        ..Inventory::default()
                    },
                )
                .unwrap();
            let mut reserve = AmmoReserve::from_vocabulary(registry.resources());
            reserve.set_exact("shells", 0);
            reserve.set_exact("cash", 0);
            registry.set_component(pawn, reserve).unwrap();
            registry.bind_pawn_seat(pawn, Seat(seat as _));
            drop(registry);
            shop.players.push(pawn);
        }
        shop
    }

    fn hold(&self, player: usize, name: &str, count: u32) {
        let mut registry = self.ctx.registry.borrow_mut();
        let pawn = self.players[player];
        let mut reserve = registry.get_component::<AmmoReserve>(pawn).unwrap().clone();
        reserve.set_exact(name, count);
        registry.set_component(pawn, reserve).unwrap();
    }

    fn set_health(&self, player: usize, value: f32) {
        let mut registry = self.ctx.registry.borrow_mut();
        let pawn = self.players[player];
        let mut health = registry
            .get_component::<HealthComponent>(pawn)
            .unwrap()
            .clone();
        health.current = value;
        registry.set_component(pawn, health).unwrap();
    }

    fn break_armor(&self, player: usize, left: f32) {
        let mut registry = self.ctx.registry.borrow_mut();
        let pawn = self.players[player];
        let mut layers = registry
            .get_component::<DefenseLayersComponent>(pawn)
            .unwrap()
            .clone();
        layers.layers[0].value = left;
        registry.set_component(pawn, layers).unwrap();
    }

    fn set_slot(&self, player: usize, name: &str, value: f32) {
        let mut table = self.ctx.slot_table.borrow_mut();
        let record = table.get_mut(name).unwrap();
        if record.schema.per_owner {
            record.set_per_seat_value(Seat(player as _), SlotValue::Number(value));
        } else {
            record.write_value(Some(SlotValue::Number(value)));
        }
    }

    fn slot(&self, player: usize, name: &str) -> f32 {
        let table = self.ctx.slot_table.borrow();
        let record = table.get(name).unwrap();
        let value = if record.schema.per_owner {
            record.per_seat_value(Seat(player as _))
        } else {
            record.value.as_ref()
        };
        match value {
            Some(SlotValue::Number(value)) => *value,
            other => panic!("`{name}` holds {other:?}"),
        }
    }

    fn holdings(&self, player: usize) -> Holdings {
        let registry = self.ctx.registry.borrow();
        let pawn = self.players[player];
        let reserve = registry.get_component::<AmmoReserve>(pawn).unwrap();
        Holdings {
            health: registry
                .get_component::<HealthComponent>(pawn)
                .unwrap()
                .current,
            armor: registry
                .get_component::<DefenseLayersComponent>(pawn)
                .unwrap()
                .layers[0]
                .value,
            shells: reserve.available("shells"),
            cash: reserve.available("cash"),
            weapons: registry
                .get_component::<Inventory>(pawn)
                .unwrap()
                .wieldables
                .iter()
                .flatten()
                .map(|weapon| {
                    registry
                        .get_component::<DescriptorProvenance>(*weapon)
                        .unwrap()
                        .canonical_name
                        .clone()
                })
                .collect(),
        }
    }

    /// Everything a refused or only previewed sale must leave alone, write
    /// notifications and refill delays included.
    fn snapshot(&self) -> String {
        let registry = self.ctx.registry.borrow();
        let table = self.ctx.slot_table.borrow();
        let players: Vec<_> = (0..self.players.len())
            .map(|player| {
                let pawn = self.players[player];
                (
                    self.holdings(player),
                    registry.get_component::<AmmoReserve>(pawn).unwrap().clone(),
                    registry.get_component::<HealthComponent>(pawn).unwrap().max,
                )
            })
            .collect();
        let slots: Vec<_> = [
            "skills.vigor",
            "skills.belt",
            "skills.pockets",
            "skills.xp",
            "team.pool",
            "vault.stock",
        ]
        .into_iter()
        .map(|name| {
            let record = table.get(name).unwrap();
            let seats: Vec<_> = (0..self.players.len())
                .map(|seat| record.written_per_seat_value(Seat(seat as _)).cloned())
                .collect();
            (record.value.clone(), seats, record.write_generation())
        })
        .collect();
        format!("{players:?} {slots:?}")
    }

    /// Sell to `player`, by a transaction they ask for. The preview must answer
    /// as the sale does and change nothing, and so must a refusal.
    fn sell(&mut self, player: usize, sale: &Sale<'_>) -> Result<Settled, Refusal> {
        let before = self.snapshot();
        let previewed = self.run(player, sale, preview);
        assert_eq!(before, self.snapshot(), "a preview changes nothing");
        if previewed.is_err() {
            let settled = self.run(player, sale, settle);
            assert_eq!(previewed, settled, "the preview answers as the sale does");
        }
        self.list("sale", sale);
        let sold = self.ask(player, "sale");
        assert_eq!(
            previewed.is_ok(),
            sold,
            "the preview answers as the sale does"
        );
        let armed = self.ctx.sales.borrow_mut().take_armed();
        let previewed_armed = previewed.as_ref().map_or(&[][..], |settled| &settled.armed);
        assert_eq!(previewed_armed, armed);
        if !sold {
            assert_eq!(before, self.snapshot(), "a refused sale changes nothing");
        }
        previewed
    }

    /// Have the mod sell `sale` as `name`, in place of any other of that name.
    fn list(&self, name: &str, sale: &Sale<'_>) {
        let mut data = self.ctx.data_registry.borrow_mut();
        let mut vocabulary = TransactionVocabulary::clone(&data.transactions);
        vocabulary.transactions.retain(|entry| entry.name != name);
        vocabulary.transactions.push(TransactionDescriptor {
            name: name.to_string(),
            cost: sale.cost.to_vec(),
            gives: sale.gives.to_vec(),
            when: sale.when.clone(),
            credits: sale.credits,
        });
        data.transactions = vocabulary.into();
    }

    /// `player` asks for `name`, as every route of buying does; whether that was
    /// reported as sold.
    fn ask(&self, player: usize, name: &str) -> bool {
        let pawn = self.players[player];
        transact(&mut self.ctx.registry.borrow_mut(), &self.ctx, pawn, name);
        let attempts = self.ctx.sales.borrow_mut().take_attempts();
        let sold = attempts.first().is_some_and(|attempt| attempt.sold);
        let expected = SaleAttempt {
            pawn,
            of: SaleOf::Transaction(name.to_string()),
            sold,
        };
        assert_eq!(attempts, [expected], "one report for each ask");
        sold
    }

    fn run(
        &mut self,
        player: usize,
        sale: &Sale<'_>,
        by: fn(&mut SettlementWorld<'_>, &Offer<'_>) -> Result<Settled, Refusal>,
    ) -> Result<Settled, Refusal> {
        by(
            &mut SettlementWorld {
                registry: &mut self.ctx.registry.borrow_mut(),
                descriptors: &self.ctx.data_registry.borrow().entities,
                scripts: Some(&self.ctx),
                warnings: &mut self.ctx.sales.borrow_mut().warnings,
            },
            &Offer {
                name: "sale",
                when: sale.when.as_ref(),
                accept: Accept::WhenItHelps,
                cost: sale.cost,
                lot: Lot::Listed(sale.gives),
                credits: sale.credits,
                payer: self.players[player],
                players: &self.players,
            },
        )
    }
}
