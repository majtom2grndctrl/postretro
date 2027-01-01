// An offer's lists with every amount read, before anything is paid or given.
// See: context/lib/items.md §2

use postretro_entities::EntityId;
use postretro_foundation::GiveDescriptor;

use super::counts::Count;
use super::expressions::read_amount;
use super::{Lot, Offer, Refusal, SettlementWorld, weapons};

/// One count to pay.
pub(super) struct Price {
    pub(super) count: Count,
    pub(super) amount: f32,
}

/// The place of a shared slot's entry: its index in the list, and in the
/// `ifOwned` list of the weapon there. However many players are credited, it
/// raises the slot once.
pub(super) type Once = (usize, Option<usize>);

/// One entry, as one credited player gets it.
pub(super) enum Part {
    Count {
        count: Count,
        /// Zero when the amount has no value: it changes nothing.
        amount: f32,
        once: Option<Once>,
    },
    Weapon {
        name: String,
        if_owned: Vec<Part>,
    },
}

impl Part {
    pub(super) fn for_each_count<'p>(&'p self, visit: &mut impl FnMut(&'p Count)) {
        match self {
            Part::Count { count, .. } => visit(count),
            Part::Weapon { if_owned, .. } => {
                for part in if_owned {
                    part.for_each_count(visit);
                }
            }
        }
    }
}

pub(super) fn read_cost(
    world: &mut SettlementWorld<'_>,
    offer: &Offer<'_>,
) -> Result<Vec<Price>, Refusal> {
    let mut prices = Vec::with_capacity(offer.cost.len());
    for (index, entry) in offer.cost.iter().enumerate() {
        let amount = entry
            .amount()
            .and_then(|amount| read_amount(world, offer.payer, amount))
            .filter(|amount| *amount >= 0.0);
        let (Some(amount), Some(count)) = (amount, Count::named_by(entry, world.scripts)) else {
            world.warnings.bad_cost(offer.name, index);
            return Err(Refusal::BadCost);
        };
        prices.push(Price { count, amount });
    }
    Ok(prices)
}

/// What each credited player gets, in the order it is given: list order, and
/// within one entry the players in turn.
pub(super) fn read_lot(world: &SettlementWorld<'_>, offer: &Offer<'_>) -> Vec<(EntityId, Part)> {
    match offer.lot {
        Lot::Listed(gives) => gives
            .iter()
            .enumerate()
            .flat_map(|(index, entry)| {
                offer
                    .credited()
                    .iter()
                    .filter_map(move |&player| Some((player, index, entry)))
            })
            .filter_map(|(player, index, entry)| {
                Some((player, read_entry(world, offer, player, index, entry)?))
            })
            .collect(),
        Lot::WorldWeapon { if_owned, .. } => if_owned
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(index, entry)| {
                let part = read_count(world, offer, offer.payer, (index, None), entry)?;
                Some((offer.payer, part))
            })
            .collect(),
    }
}

fn read_entry(
    world: &SettlementWorld<'_>,
    offer: &Offer<'_>,
    player: EntityId,
    index: usize,
    entry: &GiveDescriptor,
) -> Option<Part> {
    let GiveDescriptor::Weapon { weapon } = entry else {
        return read_count(world, offer, player, (index, None), entry);
    };
    let if_owned = weapons::if_owned(world.descriptors, weapon)
        .iter()
        .enumerate()
        .filter_map(|(nested, entry)| {
            read_count(world, offer, player, (index, Some(nested)), entry)
        })
        .collect();
    Some(Part::Weapon {
        name: weapon.clone(),
        if_owned,
    })
}

fn read_count(
    world: &SettlementWorld<'_>,
    offer: &Offer<'_>,
    player: EntityId,
    place: Once,
    entry: &GiveDescriptor,
) -> Option<Part> {
    let count = Count::named_by(entry, world.scripts)?;
    let shared = matches!(count, Count::SharedSlot(_));
    let reader = if shared { offer.payer } else { player };
    Some(Part::Count {
        amount: read_amount(world, reader, entry.amount()?).unwrap_or(0.0),
        once: shared.then_some(place),
        count,
    })
}
