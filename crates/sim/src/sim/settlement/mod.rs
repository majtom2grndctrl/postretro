// What a player pays and what players get: one run answers whether an offer
// would change anything and applies it, for world items and for sales.
// See: context/lib/items.md §2

mod counts;
mod expressions;
mod journal;
mod parts;
mod weapons;

use std::collections::{BTreeSet, HashSet};

use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor, ScriptCtx};
use postretro_foundation::{Credits, GiveDescriptor, IrNode};

use counts::Count;
use journal::Journal;
use parts::{Once, Part, Price};
use weapons::{PlannedWeapon, WeaponPlan};

/// The live state an offer reads and changes.
pub(crate) struct SettlementWorld<'w> {
    pub(crate) registry: &'w mut EntityRegistry,
    pub(crate) descriptors: &'w [EntityTypeDescriptor],
    /// Slots and expressions. The caller holds no borrow of its slot table.
    /// Without it, an offer that reads or writes either changes nothing.
    pub(crate) scripts: Option<&'w ScriptCtx>,
    pub(crate) warnings: &'w mut SettlementWarnings,
}

/// What has been warned about already: an offer may be asked about every tick.
#[derive(Debug, Default)]
pub(crate) struct SettlementWarnings {
    /// By offer name and index in its cost.
    bad_costs: HashSet<(String, usize)>,
    registry_full: bool,
}

impl SettlementWarnings {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    fn bad_cost(&mut self, offer: &str, index: usize) {
        if self.bad_costs.insert((offer.to_string(), index)) {
            log::warn!(
                "[Settlement] `{offer}`: `cost[{index}]` is negative, not finite or has no value; nothing is sold"
            );
        }
    }

    fn registry_full(&mut self, weapon: &str) {
        if !std::mem::replace(&mut self.registry_full, true) {
            log::warn!("[Settlement] the entity registry is full: cannot give `{weapon}`");
        }
    }
}

/// What the credited players are handed.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Lot<'a> {
    /// A `gives` list. A listed weapon is a fresh one.
    Listed(&'a [GiveDescriptor]),
    /// This weapon out of the world, or `if_owned` to a payer who has one.
    /// Nobody else is credited.
    WorldWeapon {
        weapon: EntityId,
        if_owned: Option<&'a [GiveDescriptor]>,
        /// The slot whose weapon the payer gives up for it, and then holds it
        /// in, where none is free.
        gives_up: Option<usize>,
    },
}

/// What the exchange must change to go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Accept {
    /// Some credited player must end with more of something given than they
    /// held before paying.
    WhenItHelps,
    /// Nothing, though a world weapon still needs a free slot. A player may
    /// take a second one where `if_owned` is absent.
    Always,
}

/// One exchange. Whether the payer is alive is the caller's to ask.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Offer<'a> {
    /// What a warning calls it.
    pub(crate) name: &'a str,
    /// A Bool over the payer that must hold.
    pub(crate) when: Option<&'a IrNode>,
    pub(crate) accept: Accept,
    /// Resources and number slots, all of them paid or none.
    pub(crate) cost: &'a [GiveDescriptor],
    pub(crate) lot: Lot<'a>,
    pub(crate) credits: Credits,
    pub(crate) payer: EntityId,
    /// Every player in the game, dead ones included.
    pub(crate) players: &'a [EntityId],
}

impl<'a> Offer<'a> {
    fn credited(&'a self) -> &'a [EntityId] {
        match (self.credits, self.lot) {
            (Credits::Everyone, Lot::Listed(_)) => self.players,
            _ => std::slice::from_ref(&self.payer),
        }
    }
}

/// What an exchange that goes through does beyond moving counts.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Settled {
    /// Players who get a weapon, sorted.
    pub(crate) armed: Vec<EntityId>,
    /// The weapon the payer gave up. The caller puts it in the world.
    pub(crate) given_up: Option<EntityId>,
}

/// Why an exchange does not go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// `when` is false or cannot be read for the payer.
    Condition,
    /// A cost is negative, not finite or has no value.
    BadCost,
    /// The payer holds too little.
    CannotPay,
    /// No credited player would gain anything.
    NothingGained,
    /// The world weapon would be taken but for a free slot.
    SlotsFull,
    /// The registry has no room for a fresh weapon.
    SpawnFailed,
}

/// Whether `offer` would go through now. Leaves the world as it was.
pub(crate) fn preview(
    world: &mut SettlementWorld<'_>,
    offer: &Offer<'_>,
) -> Result<Settled, Refusal> {
    let (journal, outcome) = exchange(world, offer)?;
    journal.restore(world);
    outcome.map(|plan| plan.settled())
}

/// Carry `offer` out whole, or change nothing.
pub(crate) fn settle(
    world: &mut SettlementWorld<'_>,
    offer: &Offer<'_>,
) -> Result<Settled, Refusal> {
    let (journal, outcome) = exchange(world, offer)?;
    let delivered = outcome.and_then(|plan| {
        let settled = plan.settled();
        plan.deliver(world)?;
        Ok(settled)
    });
    if delivered.is_err() {
        journal.restore(world);
    }
    delivered
}

/// Pay and give for real, so that each part meets the limits the parts before
/// it left. Weapons are only planned. The caller restores the journal unless
/// it keeps the result.
fn exchange(
    world: &mut SettlementWorld<'_>,
    offer: &Offer<'_>,
) -> Result<(Journal, Result<WeaponPlan, Refusal>), Refusal> {
    if let Some(when) = offer.when
        && !expressions::read_condition(world, offer.payer, when)
    {
        return Err(Refusal::Condition);
    }
    // Every amount is read before anything moves.
    let prices = parts::read_cost(world, offer)?;
    let gives = parts::read_lot(world, offer);

    let mut touched: Vec<(EntityId, &Count)> = Vec::new();
    for (player, part) in &gives {
        part.for_each_count(&mut |count| touched.push((*player, count)));
    }
    let before: Vec<Option<f32>> = touched
        .iter()
        .map(|(player, count)| count.held(world, *player))
        .collect();
    let journal = Journal::of(
        world,
        touched
            .iter()
            .copied()
            .chain(prices.iter().map(|price| (offer.payer, &price.count))),
    );

    let outcome = pay(world, offer.payer, &prices)
        .and_then(|()| give(world, offer, &gives))
        .and_then(|plan| {
            let helps = !plan.is_empty()
                || touched
                    .iter()
                    .zip(&before)
                    .any(|((player, count), before)| count.held(world, *player) > *before);
            if helps || offer.accept == Accept::Always {
                Ok(plan)
            } else {
                Err(Refusal::NothingGained)
            }
        });
    Ok((journal, outcome))
}

fn pay(world: &mut SettlementWorld<'_>, payer: EntityId, prices: &[Price]) -> Result<(), Refusal> {
    for price in prices {
        if !price.count.pay(world, payer, price.amount) {
            return Err(Refusal::CannotPay);
        }
    }
    Ok(())
}

fn give(
    world: &mut SettlementWorld<'_>,
    offer: &Offer<'_>,
    gives: &[(EntityId, Part)],
) -> Result<WeaponPlan, Refusal> {
    let mut plan = WeaponPlan::default();
    let mut raised = BTreeSet::new();
    if let Lot::WorldWeapon {
        weapon,
        if_owned,
        gives_up,
    } = offer.lot
    {
        let owned = weapons::name_of(world.registry, weapon)
            .is_some_and(|name| plan.owns(world.registry, offer.payer, name));
        let second = owned && offer.accept == Accept::Always && if_owned.is_none();
        if !owned || second {
            if !weapons::can_be_held(world.registry, weapon) {
                return Err(Refusal::NothingGained);
            }
            if plan.has_room(world.registry, offer.payer) {
                plan.add(offer.payer, PlannedWeapon::World(weapon));
                return Ok(plan);
            }
            let traded =
                gives_up.and_then(|slot| weapons::held_in(world.registry, offer.payer, slot));
            let Some(traded) = traded else {
                return Err(Refusal::SlotsFull);
            };
            plan.add(
                offer.payer,
                PlannedWeapon::Traded {
                    weapon,
                    for_: traded,
                },
            );
            return Ok(plan);
        }
    }
    for (player, part) in gives {
        give_part(world, &mut plan, &mut raised, *player, part);
    }
    Ok(plan)
}

fn give_part(
    world: &mut SettlementWorld<'_>,
    plan: &mut WeaponPlan,
    raised: &mut BTreeSet<Once>,
    player: EntityId,
    part: &Part,
) {
    match part {
        Part::Count {
            count,
            amount,
            once,
        } => {
            if once.is_none_or(|once| raised.insert(once)) {
                count.raise(world, player, *amount);
            }
        }
        Part::Weapon { name, if_owned } => {
            if plan.owns(world.registry, player, name) {
                for part in if_owned {
                    give_part(world, plan, raised, player, part);
                }
            } else if plan.has_room(world.registry, player) {
                plan.add(player, PlannedWeapon::Fresh(name.clone()));
            }
        }
    }
}

#[cfg(test)]
mod tests;
