//! Watchers rebuilt around the conditions already watched.
//! See: context/lib/scripting.md §12 (Commands to a held level)

use super::{CrossingDetector, DataRegistry, ScriptCtx, SlotTable, Watcher};

impl CrossingDetector {
    /// Rebuild the watchers from `data_registry`. One whose condition was already
    /// watched keeps what it last observed, so a crossing neither fires again nor
    /// goes missing because the set around it changed.
    pub fn recompose(
        &mut self,
        data_registry: &DataRegistry,
        slot_table: &SlotTable,
        script_ctx: &ScriptCtx,
    ) {
        let kept = std::mem::take(&mut self.watchers);
        self.initialize(data_registry, slot_table, script_ctx);
        for watcher in &mut self.watchers {
            watcher.keep_memory_of(&kept);
        }
    }
}

impl Watcher {
    /// Take the last observation of whichever of `kept` watches the same value.
    fn keep_memory_of(&mut self, kept: &[Watcher]) {
        match self {
            Self::Threshold {
                slot,
                max,
                previous,
                ..
            } => {
                let observed = kept.iter().find_map(|watcher| match watcher {
                    Self::Threshold {
                        slot: kept_slot,
                        max: kept_max,
                        previous,
                        ..
                    } if kept_slot == slot && kept_max == max => Some(*previous),
                    _ => None,
                });
                if let Some(observed) = observed {
                    *previous = observed;
                }
            }
            Self::Predicate { root, previous, .. } => {
                let observed = kept.iter().find_map(|watcher| match watcher {
                    Self::Predicate {
                        root: kept_root,
                        previous,
                        ..
                    } if kept_root == root => Some(*previous),
                    _ => None,
                });
                if let Some(observed) = observed {
                    *previous = observed;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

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

    fn fired(detector: &mut CrossingDetector, table: &RefCell<SlotTable>) -> Vec<String> {
        let fires = detector.detect(&table.borrow());
        fires.into_iter().map(|fire| fire.reaction).collect()
    }

    fn composed(crossings: Vec<CrossingDescriptor>) -> DataRegistry {
        let mut data = DataRegistry::new();
        data.populate_level(Vec::new(), crossings, &[]);
        data
    }

    // Production change this catches: a recompose that starts every
    // watcher afresh, which loses a crossing since the last look, or one that
    // forgets a met condition.
    #[test]
    fn a_condition_already_watched_keeps_what_was_last_seen() {
        for low in [low as fn(&str) -> CrossingDescriptor, low_as_a_predicate] {
            let ctx = ScriptCtx::new();
            *ctx.slot_table.borrow_mut() = table_with("test.health", Some(100.0));
            let table = std::rc::Rc::clone(&ctx.slot_table);
            let lower = |value| set(&mut table.borrow_mut(), "test.health", value);
            let mod_set = composed(vec![low("mod")]);
            let mut detector = CrossingDetector::new();
            detector.initialize(&mod_set, &table.borrow(), &ctx);

            // Crossed since the last look: the new set around it takes nothing away.
            lower(10.0);
            let level_set = composed(vec![low("level"), low("mod")]);
            detector.recompose(&level_set, &table.borrow(), &ctx);
            assert_eq!(fired(&mut detector, &table), ["level", "mod"]);

            // Already met and seen: neither fires until it is met anew.
            detector.recompose(&mod_set, &table.borrow(), &ctx);
            detector.recompose(&level_set, &table.borrow(), &ctx);
            assert!(detector.detect(&table.borrow()).is_empty());
            lower(50.0);
            assert!(detector.detect(&table.borrow()).is_empty());
            lower(5.0);
            assert_eq!(fired(&mut detector, &table), ["level", "mod"]);
        }
    }

    /// Production change this catches: memory matched by position, which would
    /// hand one condition's state to another.
    #[test]
    fn a_condition_first_watched_now_arms_on_the_present_value() {
        let ctx = ScriptCtx::new();
        *ctx.slot_table.borrow_mut() = table_with("test.health", Some(100.0));
        let table = std::rc::Rc::clone(&ctx.slot_table);
        let mut detector = CrossingDetector::new();
        detector.initialize(&composed(vec![low("mod")]), &table.borrow(), &ctx);
        set(&mut table.borrow_mut(), "test.health", 10.0);
        let other = composed(vec![low_as_a_predicate("level")]);
        detector.recompose(&other, &table.borrow(), &ctx);
        assert!(detector.detect(&table.borrow()).is_empty());
    }
}
