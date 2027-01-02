//! What a player may hold follows the mod's expressions in the host's own frames.
//! See: context/lib/scripting.md §11

use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
use postretro_foundation::{IrNode, IrValue, NumberOrIr};
use postretro_scripting_core::resource_vocabulary::commit_resource_vocabulary;
use postretro_sim::sim::defense_parameters::DefenseParameters;

use super::lifecycle_hold_test_fixtures::*;
use super::lifecycle_swap_keep_fixtures::*;
use super::lifecycle_test_fixtures::script_ctx;
use super::*;

/// `base`, and one more while the alarm is quiet.
fn one_more_in_quiet(base: f32) -> NumberOrIr {
    NumberOrIr::Ir(IrNode::Add {
        a: Box::new(IrNode::Input {
            name: ALARM.to_string(),
            owner: None,
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(base),
        }),
    })
}

fn limited_by_the_alarm(app: &App) {
    arm(app);
    let ctx = script_ctx(app);
    for player in &mut ctx.data_registry.borrow_mut().entities {
        if let Some(inventory) = &mut player.inventory {
            inventory.slots = Some(one_more_in_quiet(3.0));
        }
    }
    let scrap = ResourceDeclaration {
        name: "scrap".to_string(),
        max: one_more_in_quiet(20.0),
        refill: None,
    };
    let mut vocabulary = ResourceVocabulary::clone(ctx.registry.borrow().resources());
    vocabulary.resources.push(scrap);
    commit_resource_vocabulary(&ctx, vocabulary);
    DefenseParameters::install(&ctx);
}

// Regression: the host's tick evaluated each resource's `max` and never
// `inventory.slots`, so a player kept the slots they spawned with.
#[test]
fn the_hosts_tick_evaluates_what_a_player_may_hold() {
    let mut hold = Hold::in_source(ModSet::default(), limited_by_the_alarm);
    let limits = |hold: &Hold| {
        let resources = resources(&hold.app);
        (
            inventory(&hold.app).max_slots,
            resources.max_for("scrap").unwrap(),
        )
    };
    assert_eq!(limits(&hold), (4, 21));
    hold.alarm(true);
    hold.play(1);
    assert_eq!(limits(&hold), (3, 20));
    hold.alarm(false);
    hold.play(1);
    assert_eq!(limits(&hold), (4, 21));
}
