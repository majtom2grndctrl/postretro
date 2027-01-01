// `touchable.gives` amount expressions: per-taker evaluation, floor rounding,
// and sub-1 or non-finite values changing nothing.
// See: context/lib/items.md §1, §2

use std::sync::Arc;

use glam::{Quat, Vec3};
use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::components::touchable::TouchableComponent;
use postretro_entities::data_descriptors::{EntityTypeDescriptor, MeshDescriptor};
use postretro_entities::provenance::{DescriptorComponentKind, DescriptorSpawnPath};
use postretro_entities::registry::{ComponentKind, Transform};
use postretro_entities::slot_table::{
    NumericRange, ReplicationScope, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_entities::{DescriptorProvenance, ScriptCtx, TouchMode};
use postretro_foundation::defense::HandleRef;
use postretro_foundation::resources::{ResourceDeclaration, ResourceVocabulary};
use postretro_foundation::{
    AuthoredHandle, GiveDescriptor, IrNode, IrValue, NumberOrIr, Seat, TouchableDescriptor,
};

use super::resource_parameters::ResourceParameters;
use super::touch::TouchSystem;
use crate::collision::CollisionWorld;
use crate::collision::moving::CombinedCollisionWorld;
use crate::trigger_system::{AuthoritativePlayer, PlayerId};

fn bonus_slot() -> SlotRecord {
    SlotRecord::new(SlotSchema {
        slot_type: SlotType::Number,
        default: Some(SlotValue::Number(0.0)),
        range: Some(NumericRange {
            min: -100.0,
            max: 100.0,
        }),
        persist: false,
        readonly: false,
        ownership: SlotOwnership::Mod,
        network: ReplicationScope::None,
        per_owner: true,
        accumulate: None,
    })
}

fn floor_world() -> CollisionWorld {
    let pts = vec![
        Vec3::new(-10.0, 0.0, -10.0),
        Vec3::new(10.0, 0.0, -10.0),
        Vec3::new(10.0, 0.0, 10.0),
        Vec3::new(-10.0, 0.0, 10.0),
    ];
    CollisionWorld::from_triangles_for_test(pts, vec![[0, 1, 2], [0, 2, 3]])
}

fn item_desc(name: &str, amount: NumberOrIr) -> EntityTypeDescriptor {
    EntityTypeDescriptor {
        life_states: None,
        ghost: false,
        faction: None,
        tolerance: None,
        canonical_name: Some(name.to_string()),
        inventory: None,
        light: None,
        emitter: None,
        npc_movement: None,
        movement: None,
        weapon: None,
        weapon_speed: None,
        touchable: Some(TouchableDescriptor {
            mode: TouchMode::Auto,
            radius: 1.0,
            gives: vec![GiveDescriptor::Resource {
                resource: AuthoredHandle::from_handle(&HandleRef::Resource {
                    name: "shells".to_string(),
                }),
                amount,
            }],
            ..TouchableDescriptor::default()
        }),
        mesh: Some(MeshDescriptor {
            model: "box.glb".to_string(),
            shadow_only: false,
            attachments: Default::default(),
            shadow_bias_scale: 1.0,
            animations: Default::default(),
            default_state: None,
            locomotion: None,
            mounts: None,
            glow: None,
        }),
        health: None,
        behavior: None,
        equipment: None,
        arms: None,
    }
}

fn spawn_item(
    ctx: &ScriptCtx,
    desc: &EntityTypeDescriptor,
    pos: Vec3,
) -> postretro_entities::EntityId {
    let mut reg = ctx.registry.borrow_mut();
    let id = reg.spawn(Transform {
        position: pos,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    });
    reg.set_component(
        id,
        TouchableComponent::from_descriptor(desc.touchable.as_ref().unwrap()),
    )
    .unwrap();
    reg.set_component(id, MeshComponent::stateless("box.glb".to_string()))
        .unwrap();
    reg.set_component(
        id,
        DescriptorProvenance {
            canonical_name: desc.canonical_name.clone().unwrap(),
            owned_components: [
                DescriptorComponentKind::Touchable,
                DescriptorComponentKind::Mesh,
            ]
            .into_iter()
            .collect(),
            map_overrides: Default::default(),
            spawn_path: DescriptorSpawnPath::MapPlacement,
        },
    )
    .unwrap();
    id
}

fn spawn_player(ctx: &ScriptCtx, seat: Seat, pos: Vec3) -> postretro_entities::EntityId {
    let mut reg = ctx.registry.borrow_mut();
    let pawn = reg.spawn(Transform {
        position: pos,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    });
    reg.set_component(pawn, super::tests::trigger_movement())
        .unwrap();
    reg.bind_pawn_seat(pawn, seat);
    let vocab = reg.resources().clone();
    reg.set_component(pawn, AmmoReserve::from_vocabulary(&vocab))
        .unwrap();
    pawn
}

#[test]
fn per_taker_evaluation_floor_rounding_and_sub_one_or_non_finite_no_change() {
    let ctx = ScriptCtx::new();
    ctx.slot_table
        .borrow_mut()
        .insert("bonus.amount".to_string(), bonus_slot())
        .unwrap();
    ctx.slot_table
        .borrow_mut()
        .get_mut("bonus.amount")
        .unwrap()
        .set_per_seat_value(Seat(0), SlotValue::Number(3.9));
    ctx.slot_table
        .borrow_mut()
        .get_mut("bonus.amount")
        .unwrap()
        .set_per_seat_value(Seat(1), SlotValue::Number(0.9));
    ctx.registry
        .borrow_mut()
        .set_resource_vocabulary(Arc::new(ResourceVocabulary {
            resources: vec![ResourceDeclaration {
                name: "shells".to_string(),
                max: NumberOrIr::Literal(50.0),
                refill: None,
            }],
        }));
    ResourceParameters::install(&ctx);

    let expr_desc = item_desc(
        "bonus_box",
        NumberOrIr::Ir(IrNode::Input {
            name: "bonus.amount".to_string(),
            owner: None,
        }),
    );
    let div_zero_desc = item_desc(
        "bad_box",
        NumberOrIr::Ir(IrNode::Div {
            a: Box::new(IrNode::Const {
                value: IrValue::Number(1.0),
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(0.0),
            }),
        }),
    );
    let descriptors = [expr_desc.clone(), div_zero_desc.clone()];

    // Player 0 evaluates 3.9 -> floors to 3 and takes the item.
    let p0 = spawn_player(&ctx, Seat(0), Vec3::ZERO);
    let item0 = spawn_item(&ctx, &expr_desc, Vec3::ZERO);
    // Player 1 evaluates 0.9 -> floors to 0 -> changes nothing, item stays.
    let p1 = spawn_player(&ctx, Seat(1), Vec3::new(5.0, 0.0, 0.0));
    let item1 = spawn_item(&ctx, &expr_desc, Vec3::new(5.0, 0.0, 0.0));
    // Non-finite expression (1/0) -> changes nothing, item stays.
    let item_bad = spawn_item(&ctx, &div_zero_desc, Vec3::new(0.0, 0.0, 0.0));

    let mut touch = TouchSystem::default();
    touch.run_authoritative_tick(
        &mut ctx.registry.borrow_mut(),
        &CombinedCollisionWorld::static_only(&floor_world(), crate::collision::MovingBody::Player),
        &descriptors,
        &[
            AuthoritativePlayer {
                id: PlayerId::Local(p0),
                pawn: p0,
            },
            AuthoritativePlayer {
                id: PlayerId::Local(p1),
                pawn: p1,
            },
        ],
        &Default::default(),
        &Default::default(),
        Some(&ctx),
    );

    let reg = ctx.registry.borrow();
    assert_eq!(
        reg.get_component::<AmmoReserve>(p0)
            .unwrap()
            .available("shells"),
        3,
        "3.9 must floor to 3"
    );
    assert!(reg.is_marked_for_end_of_frame_removal(item0).unwrap());
    assert_eq!(
        reg.get_component::<AmmoReserve>(p1)
            .unwrap()
            .available("shells"),
        0,
        "0.9 floors to 0 and changes nothing"
    );
    assert!(
        reg.has_component_kind(item1, ComponentKind::Touchable)
            .unwrap()
    );
    assert!(
        reg.has_component_kind(item_bad, ComponentKind::Touchable)
            .unwrap(),
        "non-finite expression leaves item in world"
    );
}
