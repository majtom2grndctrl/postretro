// `occupancy.<tag>.inside` by scope: the evaluated player in a player-event
// condition, the event's player by `byPlayer(on.player)` and the damager by
// `byPlayer(impact.source)`, each read from where the bodies are now.
// See: context/lib/scripting.md §5 (Occupancy)

use postretro_entities::{EntityId, ScriptCtx, SlotValue, Transform};
use postretro_foundation::{
    BakedIr, BindingScope, BoundProgram, CURRENT_IR_VERSION, IrNode, IrValue, Seat, bind,
    eval_value,
};

use crate::components::health::{DamageProducer, ImpactDispatch};
use crate::ir_player_scope::PlayerConditionScope;
use crate::ir_scopes::{DispatchScope, EntityScope};
use crate::player_slots::inside_slot_value;

const SLOT: &str = "occupancy.shop.inside";

fn pawn(ctx: &ScriptCtx, seat: Seat) -> EntityId {
    let mut registry = ctx.registry.borrow_mut();
    let pawn = registry.spawn(Transform::default());
    registry.bind_pawn_seat(pawn, seat);
    pawn
}

/// A volume tagged `shop`, with nobody in it.
fn shop(ctx: &ScriptCtx) -> EntityId {
    let mut registry = ctx.registry.borrow_mut();
    let volume = registry.spawn(Transform::default());
    registry.set_tags(volume, vec!["shop".to_string()]).unwrap();
    volume
}

fn read(owner: Option<&str>) -> BakedIr {
    BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: IrNode::Input {
            name: SLOT.to_string(),
            owner: owner.map(str::to_string),
        },
    }
}

fn holds<S: BindingScope>(program: &BoundProgram<S>, scope: &S) -> bool {
    match eval_value(program, scope) {
        IrValue::Bool(value) => value,
        other => panic!("expected a Bool, got {other:?}"),
    }
}

// The slot table holds the host's own answer, here a wrong one: no scope may
// take it for another player's.
#[test]
fn each_scope_reads_its_own_player_from_where_the_bodies_are() {
    let ctx = ScriptCtx::new();
    let shop = shop(&ctx);
    let [first, second] = [pawn(&ctx, Seat(1)), pawn(&ctx, Seat(2))];
    let target = pawn(&ctx, Seat(3));
    {
        use postretro_entities::engine_state_collections::OCCUPANCY_FAMILY;
        let mut slots = ctx.slot_table.borrow_mut();
        slots.replace_family_members(&OCCUPANCY_FAMILY, &["shop".to_string()].into());
        let slot = slots.get_mut(SLOT).unwrap();
        slot.write_value(Some(SlotValue::Boolean(true)));
    }

    let condition = PlayerConditionScope::new(ctx.clone());
    condition.begin_condition();
    let evaluated = bind(&read(None), &condition).expect("a condition reads it");
    let inputs = condition.finish_condition();
    let mut event = DispatchScope::player_event(ctx.clone(), &[]);
    let of_event = bind(&read(Some("@player")), &event).expect("an event reads it");
    let mut impact = EntityScope::impact(ctx.clone());
    let of_source = bind(&read(Some("@impact.source")), &impact).expect("an impact reads it");

    let bodies: [&[EntityId]; 4] = [&[first], &[second], &[first, second], &[]];
    for inside in bodies {
        ctx.registry
            .borrow_mut()
            .settle_bodies_inside(shop, inside.iter().copied());
        for (pawn, seat) in [(first, Seat(1)), (second, Seat(2))] {
            let expected = inside.contains(&pawn);
            {
                let registry = ctx.registry.borrow();
                let slots = ctx.slot_table.borrow();
                condition.seed_player(&registry, &slots, pawn, Some(seat));
                assert!(condition.observes(&inputs));
                assert_eq!(holds(&evaluated, &condition), expected);

                event.seed_event_player(&registry, Some(pawn));
                assert_eq!(holds(&of_event, &event), expected);

                let replicated = inside_slot_value(&registry, SLOT, pawn);
                assert_eq!(replicated, Some(SlotValue::Boolean(expected)));
            }
            impact
                .seed_impact(&ImpactDispatch {
                    amount: 1.0,
                    raw: 1.0,
                    absorbed: 0.0,
                    broke: false,
                    damage_type: None,
                    damage_scale: 1.0,
                    health_before: 10.0,
                    health_after: 9.0,
                    max_health: 10.0,
                    target,
                    source: Some(pawn),
                    source_id: String::new(),
                    status: None,
                    stamp: None,
                    producer: DamageProducer::InTick,
                    point: None,
                    facing: Default::default(),
                })
                .expect("impact fire seeds");
            assert_eq!(holds(&of_source, &impact), expected);
        }
    }
}
