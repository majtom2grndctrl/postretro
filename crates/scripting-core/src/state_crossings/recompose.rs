//! Watchers rebuilt around the conditions already watched, and those armed anew
//! on a swap.
//! See: context/lib/scripting.md §12 (Commands to a held level)

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use postretro_entities::engine_state_catalog::PLAYER_COUNT_SLOTS;

use super::{
    CrossingDetector, DataRegistry, IrValue, ScriptCtx, SlotTable, SlotValue, StoreScope, Watcher,
    eval_value, read_number,
};

/// What every slot held at one moment.
#[derive(Debug)]
pub struct SlotValues(HashMap<String, Option<SlotValue>>);

impl SlotValues {
    pub fn of(slot_table: &SlotTable) -> Self {
        let slots = slot_table.iter();
        Self(
            slots
                .map(|(name, record)| (name.to_string(), record.value.clone()))
                .collect(),
        )
    }

    /// `slot_table` as it was then. A slot declared since holds its default.
    fn in_table(&self, slot_table: &SlotTable) -> SlotTable {
        let mut then = slot_table.clone();
        for (name, record) in then.iter_mut() {
            record.value = match self.0.get(name) {
                Some(value) => value.clone(),
                None => record.schema.default.clone(),
            };
        }
        then
    }
}

impl CrossingDetector {
    /// Rebuild the watchers from `data_registry`. One already watching goes on
    /// from what it last observed, so a crossing neither fires again nor goes
    /// missing because the set around it changed. One that is new arms on what
    /// the slots held at `since`, or hold now: so its first look finds a
    /// crossing made between the two.
    pub fn recompose(
        &mut self,
        data_registry: &DataRegistry,
        slot_table: &SlotTable,
        script_ctx: &ScriptCtx,
        since: Option<&SlotValues>,
    ) {
        let mut kept = std::mem::take(&mut self.watchers);
        self.initialize(data_registry, slot_table, script_ctx);
        let then = since.map(|since| {
            let mut then = script_ctx.clone();
            then.slot_table = Rc::new(RefCell::new(since.in_table(slot_table)));
            then
        });
        for watcher in &mut self.watchers {
            if !watcher.take_memory_of(&mut kept)
                && let Some(then) = &then
            {
                watcher.arm_on(then);
            }
        }
    }

    /// Start over every watcher that reads a count of the session's players: it
    /// arms on what the slots hold now, and fires for the next change.
    pub fn start_player_counts_over(&mut self, script_ctx: &ScriptCtx) {
        for watcher in &mut self.watchers {
            if watcher.reads_any(&PLAYER_COUNT_SLOTS) {
                watcher.arm_on(script_ctx);
            }
        }
    }
}

impl Watcher {
    /// Take over the last observation of the first of `kept` that watches the
    /// same value, and take that one away: each goes on as one watcher, so of two
    /// alike the second is new. False if none does.
    fn take_memory_of(&mut self, kept: &mut Vec<Watcher>) -> bool {
        let Some(index) = kept.iter().position(|kept| self.watches_what(kept)) else {
            return false;
        };
        match (self, kept.remove(index)) {
            (Self::Threshold { previous, .. }, Self::Threshold { previous: seen, .. }) => {
                *previous = seen;
            }
            (Self::Predicate { previous, .. }, Self::Predicate { previous: seen, .. }) => {
                *previous = seen;
            }
            _ => unreachable!("two that watch the same value are of one form"),
        }
        true
    }

    fn watches_what(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Threshold { slot, max, .. },
                Self::Threshold {
                    slot: other_slot,
                    max: other_max,
                    ..
                },
            ) => slot == other_slot && max == other_max,
            (Self::Predicate { root, .. }, Self::Predicate { root: other, .. }) => root == other,
            _ => false,
        }
    }

    /// Observe `script_ctx`'s slots without firing.
    fn arm_on(&mut self, script_ctx: &ScriptCtx) {
        match self {
            Self::Threshold {
                slot,
                max,
                previous,
                ..
            } => {
                let raw = read_number(&script_ctx.slot_table.borrow(), slot);
                *previous = raw.map(|raw| raw / *max);
            }
            Self::Predicate {
                program, previous, ..
            } => {
                let scope = StoreScope::script(script_ctx.clone());
                *previous = matches!(eval_value(program, &scope), IrValue::Bool(true));
            }
        }
    }

    fn reads_any(&self, slots: &[&str]) -> bool {
        match self {
            Self::Threshold { slot, .. } => slots.contains(&slot.as_str()),
            Self::Predicate { root, .. } => root
                .slot_read_names()
                .iter()
                .any(|name| slots.contains(&name.as_str())),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::data_descriptors::{CrossingCondition, CrossingDescriptor};
    use crate::ir::{IrNode, IrValue};

    use super::super::tests::{below_crossing, set, table_with};
    use super::*;

    fn low(fire: &str) -> CrossingDescriptor {
        below_crossing("test.health", 20.0, 100.0, &[fire])
    }

    fn low_as_a_predicate(fire: &str) -> CrossingDescriptor {
        let below = IrNode::Lt {
            a: Box::new(IrNode::Input {
                name: "test.health".into(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(20.0),
            }),
        };
        CrossingDescriptor {
            slot: None,
            condition: CrossingCondition::Ir(below),
            max: 1.0,
            edge: None,
            fire: vec![fire.into()],
        }
    }

    fn composed(crossings: Vec<CrossingDescriptor>) -> DataRegistry {
        let mut data = DataRegistry::new();
        data.populate_level(Vec::new(), crossings, &[]);
        data
    }

    /// A slot table, a detector over the mod's `crossings`, and what lowers
    /// the slot.
    struct Watched {
        ctx: ScriptCtx,
        detector: CrossingDetector,
    }

    impl Watched {
        fn over(crossings: Vec<CrossingDescriptor>) -> Self {
            let ctx = ScriptCtx::new();
            *ctx.slot_table.borrow_mut() = table_with("test.health", Some(100.0));
            let mut detector = CrossingDetector::new();
            detector.initialize(&composed(crossings), &ctx.slot_table.borrow(), &ctx);
            Self { ctx, detector }
        }

        fn write(&self, slot: &str, value: f32) {
            set(&mut self.ctx.slot_table.borrow_mut(), slot, value);
        }

        fn values(&self) -> SlotValues {
            SlotValues::of(&self.ctx.slot_table.borrow())
        }

        fn recompose(&mut self, crossings: Vec<CrossingDescriptor>, since: Option<&SlotValues>) {
            let slots = self.ctx.slot_table.borrow();
            let data = composed(crossings);
            self.detector.recompose(&data, &slots, &self.ctx, since);
        }

        fn fired(&mut self) -> Vec<String> {
            let fires = self.detector.detect(&self.ctx.slot_table.borrow());
            fires.into_iter().map(|fire| fire.reaction).collect()
        }
    }

    const FORMS: [fn(&str) -> CrossingDescriptor; 2] = [low, low_as_a_predicate];

    // Production change this catches: a recompose that starts every
    // watcher afresh, which loses a crossing since the last look, or one that
    // forgets a met condition.
    #[test]
    fn a_condition_already_watched_keeps_what_was_last_seen() {
        for low in FORMS {
            let mut watched = Watched::over(vec![low("mod")]);
            // Crossed since the last look: the new set takes nothing away.
            watched.write("test.health", 10.0);
            watched.recompose(vec![low("mod")], None);
            assert_eq!(watched.fired(), ["mod"]);

            // Already met and seen: it fires nothing until it is met anew.
            watched.recompose(vec![low("mod")], None);
            assert!(watched.fired().is_empty());
            watched.write("test.health", 50.0);
            assert!(watched.fired().is_empty());
            watched.write("test.health", 5.0);
            assert_eq!(watched.fired(), ["mod"]);
        }
    }

    // Production change this catches: memory that a second watcher of the same
    // value takes from the first, or one new to the set that looks no further
    // back than now.
    #[test]
    fn a_watcher_new_to_the_set_compares_with_the_values_of_then() {
        for low in FORMS {
            // Met since: seen by the watcher that was there, and still news to
            // the one that was not.
            let mut watched = Watched::over(vec![low("mod")]);
            let then = watched.values();
            watched.write("test.health", 10.0);
            assert_eq!(watched.fired(), ["mod"]);
            watched.recompose(vec![low("mod"), low("level")], Some(&then));
            assert_eq!(watched.fired(), ["level"]);
            assert!(watched.fired().is_empty(), "once");

            // Met already.
            let then = watched.values();
            watched.recompose(vec![low("mod"), low("level")], Some(&then));
            assert!(watched.fired().is_empty());

            // Met and unmet again between the two looks.
            let mut watched = Watched::over(Vec::new());
            let then = watched.values();
            watched.write("test.health", 10.0);
            watched.write("test.health", 90.0);
            watched.recompose(vec![low("level")], Some(&then));
            assert!(watched.fired().is_empty());
            watched.write("test.health", 10.0);
            assert_eq!(watched.fired(), ["level"]);
        }
    }

    #[test]
    fn with_no_values_of_then_a_new_watcher_arms_on_the_present_ones() {
        for low in FORMS {
            let mut watched = Watched::over(Vec::new());
            watched.write("test.health", 10.0);
            watched.recompose(vec![low("level")], None);
            assert!(watched.fired().is_empty());
        }
    }

    #[test]
    fn a_slot_declared_since_held_its_default() {
        for low in FORMS {
            let then = SlotValues::of(&SlotTable::new());
            let mut watched = Watched::over(Vec::new());
            let mut slots = watched.ctx.slot_table.borrow_mut();
            let slot = slots.get_mut("test.health").unwrap();
            slot.schema.default = Some(SlotValue::Number(100.0));
            drop(slots);
            watched.write("test.health", 10.0);
            watched.recompose(vec![low("level")], Some(&then));
            assert_eq!(watched.fired(), ["level"]);
        }
    }

    /// Fewer than two players are in play, and `test.health` is over
    /// `more_than`.
    fn alone_and(more_than: f32) -> CrossingDescriptor {
        let input = |name: &str| {
            Box::new(IrNode::Input {
                name: name.into(),
                owner: None,
            })
        };
        let number = |value| {
            Box::new(IrNode::Const {
                value: IrValue::Number(value),
            })
        };
        let both = IrNode::And {
            a: Box::new(IrNode::Lt {
                a: input(IN_PLAY),
                b: number(2.0),
            }),
            b: Box::new(IrNode::Lt {
                a: number(more_than),
                b: input("test.health"),
            }),
        };
        CrossingDescriptor {
            slot: None,
            condition: CrossingCondition::Ir(both),
            max: 1.0,
            edge: None,
            fire: vec!["both".into()],
        }
    }

    const IN_PLAY: &str = "session.playerCounts.inPlay";

    // Production change this catches: counts that start no watcher over, a
    // predicate that reads one of them among other slots and is passed by, or a
    // watcher of another slot that forgets what it saw.
    #[test]
    fn a_watcher_of_the_player_counts_starts_over_alone() {
        let mut watched = Watched::over(Vec::new());
        watched.write(IN_PLAY, 2.0);
        let alone = below_crossing(IN_PLAY, 2.0, 1.0, &["alone"]);
        watched.recompose(vec![alone, alone_and(5.0), low("low")], None);
        watched.write(IN_PLAY, 1.0);
        watched.write("test.health", 10.0);
        let ctx = watched.ctx.clone();
        watched.detector.start_player_counts_over(&ctx);
        assert_eq!(watched.fired(), ["low"]);

        watched.write(IN_PLAY, 2.0);
        assert!(watched.fired().is_empty());
        watched.write(IN_PLAY, 1.0);
        assert_eq!(watched.fired(), ["alone", "both"]);
    }
}
