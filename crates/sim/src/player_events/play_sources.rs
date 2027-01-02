//! The discrete `pickedUp(item?)` and `shotFired(weapon?)` sources: what the
//! tick's players took and shot, applied after its assists and before the
//! condition snapshot, so that tick's conditions see their writes.
//! See: context/lib/scripting.md §12 (Player events)

use postretro_entities::{Emitter, EntityId, PlayerKey, ScriptCtx};
use postretro_scripting_core::group_resolution::extend_with_player_pawns;

use super::{BoundTrigger, PlayerEventResidual, PlayerEventTable, TickOccurrences};

/// One thing a player did, by the descriptor it was done with.
#[derive(Clone, Copy)]
enum Deed<'a> {
    Took(&'a str),
    Shot(Option<&'a str>),
}

impl Deed<'_> {
    fn is_of(self, trigger: &BoundTrigger) -> bool {
        match (self, trigger) {
            (Self::Took(name), BoundTrigger::PickedUp { item }) => {
                item.as_deref().is_none_or(|item| item == name)
            }
            (Self::Shot(name), BoundTrigger::ShotFired { weapon }) => {
                weapon.is_none() || weapon.as_deref() == name
            }
            _ => false,
        }
    }
}

impl PlayerEventTable {
    /// Fire every `pickedUp` for the tick's takes, in the order they settled,
    /// then every `shotFired` for its shots, each in composed order. A shot is
    /// one however many pellets it throws, and a swing one whether or not it
    /// hits.
    pub(super) fn apply_takes_and_shots(
        &mut self,
        script_ctx: &ScriptCtx,
        tick: &TickOccurrences<'_>,
        residuals: &mut Vec<PlayerEventResidual>,
    ) {
        let is_bound = |trigger: &BoundTrigger| {
            matches!(
                trigger,
                BoundTrigger::PickedUp { .. } | BoundTrigger::ShotFired { .. }
            )
        };
        if !self.events.iter().any(|event| is_bound(&event.trigger)) {
            return;
        }
        let Some(dispatch_scope) = self.dispatch_scope.as_ref() else {
            return;
        };
        // Traps and NPCs shoot too.
        let pawns = &mut self.scratch.pawns;
        pawns.clear();
        extend_with_player_pawns(&script_ctx.registry.borrow(), None, pawns);

        let taken = tick.items_taken.iter();
        let taken = taken.map(|taken| (taken.pawn, Deed::Took(&taken.item)));
        let shots = tick.weapon.iter().filter(|emission| emission.is_shot());
        let shots = shots.filter_map(|shot| match shot.emitter {
            Emitter::Entity { id, .. } => Some((id, Deed::Shot(shot.weapon.as_deref()))),
            Emitter::Contacts(_) => None,
        });
        let deeds: Vec<(EntityId, Deed<'_>)> = taken
            .chain(shots)
            .filter(|(pawn, _)| self.scratch.pawns.contains(pawn))
            .collect();

        let mut dispatch_scope = dispatch_scope.borrow_mut();
        for (pawn, deed) in deeds {
            let player = PlayerKey::of(&script_ctx.registry.borrow(), pawn);
            for event in 0..self.events.len() {
                if deed.is_of(&self.events[event].trigger) {
                    self.fire_event(
                        event,
                        player,
                        pawn,
                        script_ctx,
                        &mut script_ctx.registry.borrow_mut(),
                        &mut dispatch_scope,
                        residuals,
                    );
                }
            }
        }
    }
}
