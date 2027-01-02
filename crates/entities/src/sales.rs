//! What players have tried to buy and not yet been told of, and what the
//! engine has already warned about a sale.
//! See: context/lib/items.md §4

use std::collections::HashSet;

use crate::registry::EntityId;

/// What a player tried to buy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaleOf {
    /// A transaction, by its name.
    Transaction(String),
    /// An item off a shelf, by its descriptor.
    Item(String),
}

/// One try at buying something, after the counts have moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleAttempt {
    /// The player who pays.
    pub pawn: EntityId,
    pub of: SaleOf,
    pub sold: bool,
}

/// The sales of the running level. Each route of buying writes here; player
/// events read it once a tick.
#[derive(Debug, Default)]
pub struct Sales {
    attempts: Vec<SaleAttempt>,
    /// What reactions to a sale tried to buy, for the next tick to report.
    carried: Vec<SaleAttempt>,
    /// Nothing is sold: each ask waits in `put_off`.
    closed: bool,
    put_off: Vec<(EntityId, String)>,
    armed: Vec<EntityId>,
    pub warnings: SettlementWarnings,
}

impl Sales {
    pub fn record(&mut self, attempt: SaleAttempt) {
        self.attempts.push(attempt);
    }

    /// Every attempt nobody has been told of, oldest first.
    pub fn take_attempts(&mut self) -> Vec<SaleAttempt> {
        std::mem::take(&mut self.attempts)
    }

    /// Report `attempt` on the next tick, once however often it was tried. Two
    /// reactions that each try again would otherwise double it every tick.
    pub fn carry(&mut self, attempt: SaleAttempt) {
        if !self.carried.contains(&attempt) {
            self.carried.push(attempt);
        }
    }

    /// What the last tick carried over, oldest first.
    pub fn take_carried(&mut self) -> Vec<SaleAttempt> {
        std::mem::take(&mut self.carried)
    }

    /// Sell nothing until [`Self::open`]. What is asked for meanwhile is asked for
    /// again on the next tick, once.
    pub fn close(&mut self) {
        self.closed = true;
    }

    pub fn open(&mut self) {
        self.closed = false;
    }

    /// Whether `pawn`'s ask for the transaction `name` has to wait.
    pub fn puts_off(&mut self, pawn: EntityId, name: &str) -> bool {
        let waits = |(other, wanted): &(EntityId, String)| *other == pawn && wanted == name;
        if self.closed && !self.put_off.iter().any(waits) {
            self.put_off.push((pawn, name.to_string()));
        }
        self.closed
    }

    /// The asks that waited, oldest first.
    pub fn take_put_off(&mut self) -> Vec<(EntityId, String)> {
        std::mem::take(&mut self.put_off)
    }

    /// Players a transaction handed a weapon.
    pub fn arm(&mut self, pawns: impl IntoIterator<Item = EntityId>) {
        self.armed.extend(pawns);
    }

    /// The players armed since the last call: what they hold may have changed.
    pub fn take_armed(&mut self) -> Vec<EntityId> {
        std::mem::take(&mut self.armed)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What has been warned about already: an offer may be asked about every tick.
#[derive(Debug, Default)]
pub struct SettlementWarnings {
    /// By offer name and index in its cost.
    bad_costs: HashSet<(String, usize)>,
    unknown_transactions: HashSet<String>,
    registry_full: bool,
}

impl SettlementWarnings {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn bad_cost(&mut self, offer: &str, index: usize) {
        if self.bad_costs.insert((offer.to_string(), index)) {
            log::warn!(
                "[Settlement] `{offer}`: `cost[{index}]` is negative, not finite or has no value; nothing is sold"
            );
        }
    }

    pub fn unknown_transaction(&mut self, name: &str) {
        if self.unknown_transactions.insert(name.to_string()) {
            log::warn!(
                "[Settlement] transaction `{name}` is no longer registered in `defineMod({{ transactions }})`; nothing is sold"
            );
        }
    }

    pub fn registry_full(&mut self, weapon: &str) {
        if !std::mem::replace(&mut self.registry_full, true) {
            log::warn!("[Settlement] the entity registry is full: cannot give `{weapon}`");
        }
    }
}
