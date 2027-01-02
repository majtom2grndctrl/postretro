//! Whether each player is inside a trigger or seam with a tag, as the host's
//! conditions read it and as their own machines do.
//! See: context/lib/scripting.md §5 (Occupancy)

use postretro_entities::{SeamComponent, SlotValue, SystemReactionCommand};
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::seams::SeamActivation;
use postretro_level_loader::LevelWorld;

use super::lifecycle_test_fixtures::script_ctx;
use super::open_menu_test_fixtures::*;
use super::seam_doorway_test_fixtures::INSIDE;
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::netcode::{ReplicatedSlotIdentity, apply_received_state_for_test};
use crate::session::occupancy_families::mod_scope_references;

const NEAR: u64 = 41;
const FAR: u64 = 42;
const SHOP: Vec3 = Vec3::new(-40.0, 1.2, -40.0);
/// Past the shop's wall, still in the yard around it.
const YARD: Vec3 = Vec3::new(-40.0, 1.2, -33.0);

/// A level whose script tells each player when they come into the shop and when
/// they leave it. Its condition is the one a sale at the counter would ask.
const SHOPKEEPER: &str = r#"
local Postretro = require("postretro")
local ui = require("postretro/ui")
function setupLevel()
  local occupancy = Postretro.getGameState().occupancy
  local inside = Postretro.runtime.read(occupancy:tag("shop").inside)
  local opens = Postretro.defineReaction("opens", ui.openMenu("shop"))
  local leaves = Postretro.defineReaction("leaves", ui.openMenu("thanks"))
  return {
    reactions = { opens, leaves },
    playerEvents = {
      Postretro.players():on(Postretro.becomes(inside), { opens }),
      Postretro.players():on(Postretro.ceases(inside), { leaves }),
    },
  }
end
"#;

/// [`level`]: in the source one a shop, a yard around it, and a door that is the
/// shop's too. Nothing of the next level is tagged as the shop is.
fn market(id: &str) -> LevelWorld {
    let mut world = level(id);
    world.data_script = Some(DataScriptSection {
        compiled_bytes: SHOPKEEPER.as_bytes().to_vec(),
        source_path: "shopkeeper.luau".to_owned(),
    });
    if id == SOURCE {
        let mut yard = plate_volume("yard", SHOP);
        yard.aabb_max[2] += 10.0;
        world.trigger_volumes = vec![plate_volume("shop", SHOP), yard];
        for entity in &mut world.map_entities {
            if entity.classname == postretro_level_format::seams::SEAM_CLASSNAME {
                entity.tags = vec!["shop".to_owned()];
            }
        }
    }
    world
}

/// [`market`], whose door nobody goes through by standing in it.
fn market_with_a_handle_on_its_door(id: &str) -> LevelWorld {
    let mut world = market(id);
    for seam in &mut world.seams.seams {
        seam.activation = SeamActivation::Use;
    }
    world
}

fn read(app: &App, slot: &str) -> Option<SlotValue> {
    let ctx = script_ctx(app);
    let slots = ctx.slot_table.borrow();
    slots.get(slot).and_then(|slot| slot.value.clone())
}

/// `id`'s own machine takes what the host sent it since the last time.
#[track_caller]
fn receive(party: &mut Party, id: u64) {
    let guest = party.guests.iter().find(|guest| guest.id == id).unwrap();
    let session = guest.view.app.session.as_ref().unwrap();
    let runtime = &session.scripting.script_runtime;
    let identity = ReplicatedSlotIdentity::borrowed(
        runtime.committed_mod_identity().map(|(id, _)| id),
        runtime.store_identity(),
        runtime.committed_store_slots(),
    );
    let table = &mut session.scripting.script_ctx.slot_table.borrow_mut();
    let written = apply_received_state_for_test(table, &identity, party.relay.client(id));
    assert!(
        written,
        "{id} reads what the host sent, not what it began with"
    );
}

/// Whether the host, [`NEAR`] and [`FAR`] are inside the shop, each on their own
/// screen, and how many the counts say are.
#[track_caller]
fn assert_inside(party: &mut Party, inside: [bool; 3], occupants: f32, what: &str) {
    const SLOT: &str = "occupancy.shop.inside";
    party.frames(6);
    for id in [NEAR, FAR] {
        receive(party, id);
    }
    let on_screen = |id, slot| read(&party.guest(id).view.app, slot);
    let host = read(&party.relay.app, SLOT);
    let [near, far] = [NEAR, FAR].map(|id| on_screen(id, SLOT));
    let reads = inside.map(|inside| Some(SlotValue::Boolean(inside)));
    assert_eq!([host, near, far], reads, "{what}");
    let counted = Some(SlotValue::Number(occupants));
    let slot = "occupancy.shop.occupants";
    assert_eq!(read(&party.relay.app, slot), counted, "{what}");
    assert_eq!(on_screen(FAR, slot), counted, "{what}: on a screen");
}

fn arm_the_door(party: &mut Party, armed: bool) {
    let app = party.app();
    let door = app.seam_stage.index_by_name(DOOR).unwrap();
    let door = app.seam_stage.entity(door).unwrap();
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let mut component = registry
        .get_component::<SeamComponent>(door)
        .unwrap()
        .clone();
    component.armed = armed;
    registry.set_component(door, component).unwrap();
}

/// Everyone's mod reads the shop's tag too, so its family outlives a level.
fn read_by_the_mod(party: &mut Party) {
    let mut apps = vec![&mut party.relay.app];
    apps.extend(party.guests.iter_mut().map(|guest| &mut guest.view.app));
    for app in apps {
        let ctx = script_ctx(app);
        let level_set = ctx.data_registry.borrow().player_events.clone();
        let events = level_set.into_iter().map(|event| event.descriptor);
        ctx.data_registry
            .borrow_mut()
            .replace_global_player_events(events.take(1).collect());
        let references = mod_scope_references(&ctx, []);
        assert!(references.keys.contains("shop"), "a player event reads it");
        let families = &mut app.session.as_mut().unwrap().occupancy_families;
        families.commit_mod(&references, &mut ctx.slot_table.borrow_mut());
    }
}

#[test]
fn shop_walk_off_refuses_downed_body_counted_seam_tag_counted_replicated_and_p16_level_change_clears()
 {
    let mut party = shopping(market_with_a_handle_on_its_door, &[NEAR, FAR]);
    assert_inside(&mut party, [false; 3], 0.0, "everyone is outside");

    // Off the counter's trigger with the menu still up, over and over.
    for visit in 1..=3 {
        party.stand(NEAR, SHOP);
        assert_inside(&mut party, [false, true, false], 1.0, "a guest is in");
        assert_eq!(guest_menus(&party, NEAR), ["shop"], "visit {visit}");
        party.stand(NEAR, YARD);
        assert_inside(&mut party, [false; 3], 0.0, "and out in the yard");
        assert_eq!(guest_menus(&party, NEAR), ["shop", "thanks"]);
        close(guest_app(&mut party, NEAR));
        close(guest_app(&mut party, NEAR));
    }
    assert!(guest_menus(&party, FAR).is_empty(), "the other never was");
    party.stand_host(SHOP);
    party.stand(FAR, SHOP + Vec3::Z * 1.5);
    assert_inside(&mut party, [true, false, true], 2.0, "the two others");
    party.stand(FAR, aside(2));
    assert_inside(&mut party, [true, false, false], 1.0, "the host alone");
    party.stand_host(aside(0));

    // A body that lies there is inside, whoever the counts leave out.
    party.stand(NEAR, SHOP);
    party.wound(party.relay.pawn(NEAR).unwrap(), 0.0);
    assert_inside(&mut party, [false, true, false], 0.0, "a body");
    party.wound(party.relay.pawn(NEAR).unwrap(), FULL);
    assert_inside(&mut party, [false, true, false], 1.0, "back up");
    party.stand(NEAR, aside(1));
    assert_inside(&mut party, [false; 3], 0.0, "out again");

    // A seam with the tag, armed or not.
    for armed in [true, false] {
        arm_the_door(&mut party, armed);
        party.stand(NEAR, INSIDE);
        assert_inside(&mut party, [false, true, false], 1.0, "in the door");
        party.stand(NEAR, aside(1));
        assert_inside(&mut party, [false; 3], 0.0, "out of it");
    }

    // The next level begins with nobody in the last one's shop.
    for through_the_door in [false, true] {
        let mut party = shopping(market, &[NEAR, FAR]);
        read_by_the_mod(&mut party);
        party.stand(NEAR, SHOP);
        party.stand_host(SHOP + Vec3::Z * 1.5);
        assert_inside(&mut party, [true, true, false], 2.0, "in the shop");
        if through_the_door {
            party.swap(&[NEAR]);
        } else {
            let ctx = script_ctx(party.app());
            ctx.system_commands.push(SystemReactionCommand::LoadLevel {
                map: DESTINATION.into(),
                dispatch_source: "test".into(),
            });
            party.app().dispatch_system_commands();
        }
        party.until_all_play_at(DESTINATION);
        let way = if through_the_door { "a swap" } else { "a load" };
        assert_inside(&mut party, [false; 3], 0.0, way);
        for menus in [menus(&party.relay.app), guest_menus(&party, NEAR)] {
            assert!(
                !menus.contains(&"shop".to_string()),
                "{way}: nobody came into it"
            );
        }
    }
}
