//! Levels whose plates, players and buttons open menus, for a party or for one
//! player: whole host frames, real triggers and player events, and each guest's
//! own modal stack fed by what its link brings.
//! See: context/lib/testing_guide.md §4 · context/lib/ui.md §4

use std::time::Instant;

use postretro_foundation::asks::PressTarget;
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::trigger_volumes::TriggerVolumeRecord;
use postretro_level_loader::LevelWorld;
use postretro_sim::scripting::reactions::system_commands::register_system_reaction_primitives;
use postretro_sim::scripting_systems::reaction_scheduler::{
    SchedulerRole, register_reaction_control_primitives,
};
use postretro_ui::demo::build_frontend_menu_descriptor;
use postretro_ui::modal_stack::ScopeTier;
use postretro_ui::tree::{FocusRect, FocusRectList, NodeInteraction};

use super::lifecycle_load_tests::TestExit;
use super::lifecycle_test_fixtures::drop_in_flight_load;
use super::seam_party_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::frame_loop::offscreen_frame::OffscreenFrame;
use crate::startup::settle_test_fixtures::{SETTLED, hold_level};

/// The trees every mod here registers.
const TREES: [&str; 6] = ["shop", "offer", "thanks", "perks", "confirm", "welcome"];
/// What a player's own button opens.
pub(super) const PAUSE: &str = "pauseMenu";

/// The source level's plates, in map order. Each opens what its reaction says.
const PLATES: [&str; 10] = [
    "counter",
    "bell",
    "desk",
    "later",
    "later_all",
    "crowd",
    "ask_go",
    "go_ask",
    "again",
    "shout",
];

/// `setupLevel` of the source level.
const SHOPS: &str = r#"
local Postretro = require('postretro')
local ui = require("postretro/ui")
function setupLevel()
  local reactions, triggerEvents = {}, {}
  local function react(name, body)
    local reaction = Postretro.defineReaction(name, body)
    table.insert(reactions, reaction)
    return reaction
  end
  local function plate(tag, body)
    local opens = react(tag, body)
    for _, t in ipairs(Postretro.getMapEntities("trigger", { tag = tag })) do
      table.insert(triggerEvents, t:on("enter", { opens }))
    end
  end
  plate("counter", ui.openMenu("shop"))
  plate("bell", ui.openMenu("shop", { audience = "everyone" }))
  plate("desk", ui.showDialog("offer", "offer.taken"))
  plate("shout", ui.showDialog("offer", "offer.taken", { audience = "everyone" }))
  plate("later", { Postretro.wait(500), ui.openMenu("shop") })
  plate("later_all", { Postretro.wait(500), ui.openMenu("shop", { audience = "everyone" }) })
  plate("crowd", function(on)
    return ui.openMenu("shop", { audience = on.trigger })
  end)
  plate("ask_go", { ui.openMenu("shop", { audience = "everyone" }), ui.loadLevel("seam-destination") })
  plate("go_ask", { ui.loadLevel("seam-destination"), ui.openMenu("shop", { audience = "everyone" }) })
  plate("again", { ui.openMenu("shop", { audience = "everyone" }), ui.restartLevel() })
  react("offer.taken", ui.openMenu("thanks"))
  react("shop.confirm", ui.openMenu("confirm"))
  react("shop.slow", { Postretro.wait(200), ui.openMenu("confirm") })
  local hurt = react("hurt", ui.openMenu("perks"))
  local health = Postretro.getGameState().player.health
  return {
    reactions = reactions,
    triggerEvents = triggerEvents,
    playerEvents = {
      Postretro.players():on(Postretro.becomes(Postretro.runtime.read(health):lt(50)), { hurt }),
    },
  }
end
"#;

/// `setupLevel` of a next level that greets whoever loads it.
const GREETS_ALL: &str = r#"
local Postretro = require('postretro')
local ui = require("postretro/ui")
function setupLevel()
  return { reactions = { Postretro.defineReaction("levelLoad", ui.openMenu("welcome")) } }
end
"#;

/// `setupLevel` of a next level that greets whoever arrives by its seam.
const GREETS_ARRIVALS: &str = r#"
local Postretro = require('postretro')
local ui = require("postretro/ui")
function setupLevel()
  local welcome = Postretro.defineReaction("welcome", ui.openMenu("welcome"))
  local seamEvents = {}
  for _, s in ipairs(Postretro.getMapEntities("seam")) do
    table.insert(seamEvents, s:on("arrive", { welcome }))
  end
  return { reactions = { welcome }, seamEvents = seamEvents }
end
"#;

fn script(source: &str) -> Option<DataScriptSection> {
    Some(DataScriptSection {
        compiled_bytes: source.as_bytes().to_vec(),
        source_path: "menus.luau".to_owned(),
    })
}

/// A plate's middle, where a body stands on it.
pub(super) fn plate(tag: &str) -> Vec3 {
    let index = PLATES.iter().position(|plate| *plate == tag).unwrap();
    Vec3::new(-40.0, 1.2, -40.0 + 8.0 * index as f32)
}

/// Clear of every plate and of the door.
pub(super) fn aside(index: usize) -> Vec3 {
    Vec3::new(-20.0, 1.2, -10.0 + 3.0 * index as f32)
}

pub(super) fn plate_volume(tag: &str, at: Vec3) -> TriggerVolumeRecord {
    TriggerVolumeRecord {
        name: tag.to_owned(),
        tags: vec![tag.to_owned()],
        aabb_min: (at - Vec3::new(3.0, 2.0, 3.0)).to_array(),
        aabb_max: (at + Vec3::new(3.0, 2.0, 3.0)).to_array(),
        activation: 0,
        target_tag: String::new(),
        command: 4,
        command_arg: String::new(),
        fire_mode: 1,
        rearm_ms: 0.0,
        enabled_on_spawn: true,
        on_fire: String::new(),
        on_exit: String::new(),
        target_scope: Default::default(),
    }
}

/// [`level`], the source one with its plates.
pub(super) fn shops(id: &str) -> LevelWorld {
    let mut world = level(id);
    if id == SOURCE {
        world.trigger_volumes = PLATES
            .iter()
            .map(|tag| plate_volume(tag, plate(tag)))
            .collect();
        world.data_script = script(SHOPS);
    }
    world
}

/// [`shops`], the next level greeting whoever loads it.
pub(super) fn shops_then_a_greeting(id: &str) -> LevelWorld {
    let mut world = shops(id);
    if id != SOURCE {
        world.data_script = script(GREETS_ALL);
    }
    world
}

/// [`shops`], the next level greeting whoever arrives by its seam.
pub(super) fn shops_then_a_greeting_at_the_door(id: &str) -> LevelWorld {
    let mut world = shops(id);
    if id != SOURCE {
        world.data_script = script(GREETS_ARRIVALS);
    }
    world
}

/// `app`'s mod has the menus and the verbs that open them.
fn with_menus(app: &mut App, role: SchedulerRole) {
    let session = app.session.as_mut().unwrap();
    for name in TREES {
        session.modal_stack.registry_mut().register(
            name,
            build_frontend_menu_descriptor(),
            ScopeTier::Mod,
            false,
        );
    }
    session.modal_stack.registry_mut().register(
        PAUSE,
        build_frontend_menu_descriptor(),
        ScopeTier::Engine,
        false,
    );
    let scripting = &mut session.scripting;
    register_system_reaction_primitives(&mut scripting.system_registry);
    register_reaction_control_primitives(
        &mut scripting.sequence_registry,
        scripting.scheduler.clone(),
    );
    scripting.scheduler.set_role(role);
}

/// The host and `ids` in the source one of `levels`, each clear of its plates.
pub(super) fn shopping(levels: Levels, ids: &[u64]) -> Party {
    playing(levels, ids, |app, role| {
        give_health(app);
        with_menus(app, role);
    })
}

/// [`shopping`], where `equip` gives an engine the mod everyone plays.
pub(super) fn playing(
    levels: Levels,
    ids: &[u64],
    equip: impl Fn(&mut App, SchedulerRole),
) -> Party {
    let mut app = seam_app();
    equip(&mut app, SchedulerRole::Host);
    let mut party = Party::hosted_by(app, levels);
    party.stand_host(aside(0));
    for &id in ids {
        party.join(id);
        let guest = guest_app(&mut party, id);
        // The host's mod is the guest's too, or they agree on no slot's range.
        equip(guest, SchedulerRole::Client);
    }
    party.until("everyone plays", |party| {
        ids.iter().all(|&id| party.relay.pawn(id).is_some())
    });
    for (index, &id) in ids.iter().enumerate() {
        party.stand(id, aside(1 + index));
    }
    party.frames(12);
    party
}

/// The menus up on `app`'s screen, bottom first.
pub(super) fn menus(app: &App) -> Vec<String> {
    let entries = app.session.as_ref().unwrap().modal_stack.entries();
    entries.into_iter().map(|entry| entry.name).collect()
}

/// The menus up on `id`'s screen.
pub(super) fn guest_menus(party: &Party, id: u64) -> Vec<String> {
    menus(&party.guest(id).view.app)
}

pub(super) fn guest_app(party: &mut Party, id: u64) -> &mut App {
    let guest = party.guests.iter_mut().find(|guest| guest.id == id);
    &mut guest.unwrap().view.app
}

/// The player at `app` presses a button whose `onPress` is `on_press`.
pub(super) fn press(app: &mut App, on_press: impl Into<PressTarget>) {
    app.session.as_mut().unwrap().ui_focus_rects = Some(FocusRectList {
        rects: vec![FocusRect {
            id: "button".to_string(),
            rect: [0.0, 0.0, 100.0, 20.0],
            z: 0,
            group: None,
            neighbors: Default::default(),
            interaction: Some(NodeInteraction::Button {
                on_press: on_press.into(),
                repeat_on_hold: None,
            }),
            selected: None,
            checked: None,
            disabled: false,
            tablist: None,
            clip: None,
        }],
        ..Default::default()
    });
    app.fire_focused_button_activation(Some("button"));
    app.dispatch_system_commands();
}

/// The player at `app` closes the menu on top.
pub(super) fn close(app: &mut App) {
    press(app, postretro_ui::actions::CLOSE_DIALOG_ACTION);
}

/// One player, alone, in the source one of `levels`.
pub(super) struct Solo {
    pub(super) app: App,
    levels: Levels,
}

impl Solo {
    pub(super) fn of(levels: Levels) -> Self {
        let mut app = seam_app();
        give_health(&app);
        with_menus(&mut app, SchedulerRole::Host);
        Self::playing(app, levels)
    }

    /// The mod `app` has, in the source one of `levels`. No frame has run.
    pub(super) fn installed(mut app: App, levels: Levels) -> Self {
        install(&mut app, SOURCE, levels(SOURCE));
        Self { app, levels }
    }

    /// [`Self::of`], with the mod `app` has.
    pub(super) fn playing(app: App, levels: Levels) -> Self {
        let mut solo = Self::installed(app, levels);
        solo.stand(aside(0));
        solo.frames(4);
        solo
    }

    pub(super) fn stand(&self, position: Vec3) {
        place(&self.app, local_pawn(&self.app), position, 0.0, Vec3::ZERO);
    }

    /// A whole frame with one tick, or one of its loading screen.
    pub(super) fn frame(&mut self) {
        let exit = TestExit::default();
        let app = &mut self.app;
        let mut frame = OffscreenFrame::owing(app, 1);
        if app.boot_state == BootState::Running {
            app.poll_beside_level_load(&exit);
            frame.play(app, &exit);
            return;
        }
        let load = app.level_load.clone().expect("a level loads");
        let id = load.entry.catalog_id.clone().expect("a catalog level");
        drop_in_flight_load(app);
        hold_level(app, load, (self.levels)(&id), Instant::now());
        app.advance_settle(SETTLED, Instant::now());
        app.commit_held_level_without_renderer();
    }

    pub(super) fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }
}
