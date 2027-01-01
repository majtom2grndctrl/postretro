//! What a door's wait tells the level's script, in both languages: `waiting`,
//! then `ready` or `cancelled`, each once, through whole frames of play; and the
//! warning for a level that opens the door its players crossed by.
//! See: context/lib/entity_model.md §7e · context/lib/scripting.md §12

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use log::Level;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::components::seam::SeamComponent;
use postretro_entities::data_descriptors::HealthDescriptor;
use postretro_entities::{ComponentKind, EntityId, SeamEvent};
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::seams::SEAM_CLASSNAME;
use postretro_level_loader::{LevelWorld, MapLight};
use postretro_sim::scripting::reactions::registry::register_mover_reaction_primitives;
use postretro_sim::seam_system::SeamDoorEvent;
use postretro_test_log_capture::LogCapture;

use super::lifecycle_commit_run_fixtures::data_script;
use super::lifecycle_commit_swap_tests::run_past_map_lights;
use super::lifecycle_load_tests::TestExit;
use super::lifecycle_test_fixtures::{map_light, script_ctx};
use super::seam_doorway_test_fixtures::*;
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::frame_loop::offscreen_frame::OffscreenFrame;
use crate::scripting::primitives::light::register_sequenced_light_primitives;
use crate::seam_transition::PrefetchEnd;
use crate::startup::LevelRequest;

/// Inside the hatch, and only there.
const IN_THE_HATCH: Vec3 = Vec3::new(60.0, 1.2, 0.0);

/// Each seam's three events say so, by the seam's place in the map. So does a
/// reaction its brush names for `ready`.
const TELLS_TS: &str = r#"
import { defineReaction, getMapEntities } from "postretro";

export function setupLevel() {
  const events = ["waiting", "ready", "cancelled"] as const;
  const seams = getMapEntities("seam");
  const said = seams.map((_, i) => events.map((event) => defineReaction(
    `${i} ${event}`, { primitive: "note", args: { what: `${i} ${event}` } } as any,
  )));
  const brush = defineReaction("lamps.up", { primitive: "note", args: { what: "lamps up" } } as any);
  return {
    reactions: [...said.flat(), brush],
    seamEvents: seams.flatMap((s, i) => events.map((event, at) => s.on(event, [said[i][at]]))),
  };
}
"#;

const TELLS_LUAU: &str = r#"
function setupLevel()
  local events = { "waiting", "ready", "cancelled" }
  local reactions, seamEvents = {}, {}
  for i, s in ipairs(getMapEntities("seam")) do
    for _, event in ipairs(events) do
      local what = `{i - 1} {event}`
      local said = defineReaction(what, { primitive = "note", args = { what = what } })
      table.insert(reactions, said)
      table.insert(seamEvents, s:on(event, { said }))
    end
  end
  table.insert(reactions, defineReaction("lamps.up", { primitive = "note", args = { what = "lamps up" } }))
  return { reactions = reactions, seamEvents = seamEvents }
end
"#;

/// The level script in each language, as the build bakes it.
fn both_languages() -> [DataScriptSection; 2] {
    baked(TELLS_TS, TELLS_LUAU)
}

fn baked(typescript: &str, luau: &str) -> [DataScriptSection; 2] {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tells.ts");
    std::fs::write(&path, typescript).unwrap();
    let bundled = postretro_script_compiler::bundle_entry(&path).expect("it bundles");
    let script = |compiled: &str, source_path: &str| DataScriptSection {
        compiled_bytes: compiled.as_bytes().to_vec(),
        source_path: source_path.to_string(),
    };
    [script(&bundled, "tells.ts"), script(luau, "tells.luau")]
}

/// The doorway between two levels, played a frame at a time with the running
/// one's script listening.
struct Told {
    seam: Doorway,
    heard: Rc<RefCell<Vec<String>>>,
}

impl Told {
    /// The level past the door is on its way.
    fn loading(script: &DataScriptSection, edit: impl FnOnce(&mut LevelWorld)) -> Self {
        Self::listening(Doorway::loading(|world| {
            world.data_script = Some(script.clone());
            edit(world);
        }))
    }

    fn listening(mut seam: Doorway) -> Self {
        let heard = Rc::<RefCell<Vec<String>>>::default();
        let says = Rc::clone(&heard);
        let session = seam.app.session.as_mut().unwrap();
        let system = &mut session.scripting.system_registry;
        system.register("note", move |args, _| {
            let what = args["what"].as_str().unwrap();
            says.borrow_mut().push(what.to_owned());
            Ok(())
        });
        Self { seam, heard }
    }

    /// The host waits in the door, and the script heard of it once.
    fn waiting(script: &DataScriptSection) -> Self {
        let mut told = Self::loading(script, |_| ());
        assert_eq!(told.play(2), [""; 0], "nobody is in a seam");
        told.seam.stand_host(INSIDE);
        assert_eq!(told.play(3), ["0 waiting"]);
        assert!(told.seam.app.seam_transition.wait_open());
        told
    }

    /// `frames` whole frames, whose ticks move nobody. What the script heard.
    fn play(&mut self, frames: usize) -> Vec<String> {
        for _ in 0..frames {
            let app = &mut self.seam.app;
            let mut frame = OffscreenFrame::owing(app, 0);
            app.dispatch_prefetch_target();
            app.poll_beside_level_load(&TestExit::default());
            trigger_tick(app);
            frame.play(app, &TestExit::default());
            self.seam.finish_frame();
        }
        self.heard.take()
    }

    /// The level is ready, and the wait over. `says`: what the script heard.
    fn get_ready(&mut self, says: &[&str]) {
        self.seam.deliver(|_| ());
        self.seam.finish_frame();
        assert_eq!(self.play(1), says);
        assert!(self.seam.app.seam_transition.swap_queued());
    }
}

/// The lamps example of docs/level-seams.md, in each language.
fn documented_lamps() -> [DataScriptSection; 2] {
    let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/level-seams.md");
    let docs = std::fs::read_to_string(docs).unwrap().replace("\r\n", "\n");
    let block = |language: &str| {
        let opening = format!("```{language}\n");
        let blocks = docs.split(&opening).skip(1);
        let mut blocks = blocks.map(|rest| rest.split("```").next().unwrap().to_owned());
        blocks.find(|block| block.contains("airlock.powering"))
    };
    baked(&block("typescript").unwrap(), &block("luau").unwrap())
}

/// The airlock pair's own script, in each language.
fn airlock_script() -> [DataScriptSection; 2] {
    let script = |language: &str| {
        let content = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/dev/scripts");
        std::fs::read_to_string(format!("{content}/airlock-seam.{language}")).unwrap()
    };
    baked(&script("ts"), &script("luau"))
}

/// The lamp of the level running, as bright as the frame at `time` draws it.
fn lamp_at(app: &mut App, time: f32) -> f32 {
    let ctx = script_ctx(app);
    let bridge = &mut app.presentation.light_bridge;
    let update = bridge.update(&mut ctx.registry.borrow_mut(), time, 0.0);
    update.expect("the level has a lamp").effective_brightness[0]
}

fn disarm(seam: &Doorway) {
    let door = seam.app.seam_stage.entity(DOOR_SEAM).expect("it is bound");
    let ctx = script_ctx(&seam.app);
    let mut registry = ctx.registry.borrow_mut();
    let mut component = registry
        .get_component::<SeamComponent>(door)
        .unwrap()
        .clone();
    component.armed = false;
    registry.set_component(door, component).unwrap();
}

fn kill(app: &App, pawn: EntityId) {
    let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
        max: 100.0,
        ..Default::default()
    });
    (health.current, health.death_handled) = (0.0, true);
    let ctx = script_ctx(app);
    ctx.registry
        .borrow_mut()
        .set_component(pawn, health)
        .unwrap();
}

fn brush_lamps(world: &mut LevelWorld) {
    let door = &mut world.seams.seams[usize::from(DOOR_SEAM)];
    door.reactions.on_ready = "lamps.up".to_owned();
}

#[test]
fn a_wait_that_ends_in_a_swap_tells_waiting_and_ready_once_each() {
    for script in both_languages() {
        let mut told = Told::loading(&script, brush_lamps);
        told.seam.stand_host(INSIDE);
        assert_eq!(told.play(3), ["0 waiting"]);
        told.get_ready(&["lamps up", "0 ready"]);
        assert_eq!(
            told.seam.runs(),
            SOURCE,
            "told before the last frame it draws"
        );
        assert_eq!(told.play(3), [""; 0]);
        assert_eq!(told.seam.runs(), DESTINATION);
    }
}

#[test]
fn a_swap_with_no_wait_before_it_tells_nothing() {
    for script in both_languages() {
        let mut told = Told::loading(&script, brush_lamps);
        told.seam.deliver(|_| ());
        told.seam.finish_frame();
        told.seam.stand_host(INSIDE);
        assert_eq!(told.play(3), [""; 0]);
        assert_eq!(told.seam.runs(), DESTINATION);
    }
}

#[test]
fn a_wait_given_up_with_the_level_running_on_tells_cancelled_once() {
    type GivesUp = fn(&mut Told);
    let ways: [(&str, GivesUp, &[&str]); 4] = [
        (
            "its player leaves",
            |told| told.seam.stand_host(OUTSIDE),
            &["0 cancelled"],
        ),
        (
            "it is disarmed",
            |told| disarm(&told.seam),
            &["0 cancelled"],
        ),
        (
            "its player dies there and respawns elsewhere",
            |told| {
                kill(&told.seam.app, local_pawn(&told.seam.app));
                assert_eq!(told.play(4), [""; 0], "a dead player waits on");
                told.seam.stand_host(OUTSIDE);
            },
            &["0 cancelled"],
        ),
        (
            "it empties as another seam is entered",
            |told| {
                told.seam.stand_host(OUTSIDE);
                seat_guest(&mut told.seam.app, IN_THE_HATCH, 0.0);
            },
            &["0 cancelled", "1 waiting"],
        ),
    ];
    for script in both_languages() {
        for (way, gives_up, expected) in ways {
            let mut told = Told::waiting(&script);
            gives_up(&mut told);
            assert_eq!(told.play(4), expected, "{way}");
            assert!(told.seam.app.level_requests.is_empty(), "{way}");
        }
    }
}

// The host leaves the seam and its window in one tick. The level beyond goes
// once the frame's evaluation is done, as the pools' step lets go of it.
#[test]
fn a_seam_and_its_window_that_empty_at_once_tell_cancelled_and_then_let_the_level_go() {
    for script in both_languages() {
        let mut told = Told::waiting(&script);
        told.seam.stand_host(OUTSIDE);
        told.seam.cell = WEST;
        assert_eq!(told.play(1), ["0 cancelled"]);
        let app = &mut told.seam.app;
        assert!(app.end_prefetch(PrefetchEnd::WindowEmpty), "it was held");
        assert_eq!(told.play(3), [""; 0]);
        assert!(told.seam.app.level_requests.is_empty());
    }
}

#[test]
fn a_wait_that_ends_any_other_way_never_tells_cancelled() {
    type Ends = fn(&mut Told);
    let ways: [(&str, Ends, &str); 5] = [
        (
            "behind a loading screen",
            |told| {
                let app = &mut told.seam.app;
                app.end_prefetch(PrefetchEnd::Failed("a test's"));
                assert_eq!(told.play(1), [""; 0]);
                assert_eq!(told.seam.app.level_requests.len(), 1, "it asked for one");
                told.seam.app.level_requests.clear();
                told.seam.stand_host(OUTSIDE);
            },
            SOURCE,
        ),
        (
            "a level asked for",
            |told| {
                let third = LevelSource::Catalog(THIRD.into());
                let app = &mut told.seam.app;
                app.enqueue_level_request(LevelRequest::Load(third));
                app.change_levels();
                install(app, THIRD, two_seam_world(SOURCE));
            },
            THIRD,
        ),
        (
            "a suspend, and the level entered again",
            |told| {
                let app = &mut told.seam.app;
                app.suspend_platform();
                assert_eq!(told.heard.take(), [""; 0]);
                let app = &mut told.seam.app;
                app.boot_state = BootState::Frontend;
                install(app, SOURCE, two_seam_world(THIRD));
            },
            SOURCE,
        ),
        (
            "a swap, its seam disarmed on the frame that passed it",
            |told| {
                told.get_ready(&["0 ready"]);
                disarm(&told.seam);
            },
            DESTINATION,
        ),
        (
            "ready, and its swap then dropped",
            |told| {
                told.get_ready(&["0 ready"]);
                let app = &mut told.seam.app;
                app.enqueue_level_request(LevelRequest::Unload);
                app.change_levels();
                assert!(!app.seam_transition.swap_queued());
                install(app, SOURCE, two_seam_world(THIRD));
            },
            SOURCE,
        ),
    ];
    for script in both_languages() {
        for (way, ends, runs) in ways {
            let mut told = Told::waiting(&script);
            ends(&mut told);
            assert_eq!(told.play(3), [""; 0], "{way}");
            assert_eq!(told.seam.runs(), runs, "{way}");
        }
    }
}

#[test]
fn a_doors_event_names_everyone_in_the_seam_as_it_was_asked() {
    let mut seam = Doorway::loading(|_| ());
    seam.stand_host(INSIDE);
    seat_guest(&mut seam.app, INSIDE + Vec3::Z, 0.0);
    let ctx = script_ctx(&seam.app);
    let host = local_pawn(&seam.app);
    let everyone: Vec<EntityId> = {
        let registry = ctx.registry.borrow();
        let players = registry.query_by_component_and_tag(ComponentKind::PlayerMovement, None);
        players.map(|(pawn, _)| pawn).collect()
    };
    let told = |event, activators: &[EntityId]| SeamDoorEvent {
        index: DOOR_SEAM,
        event,
        activators: activators.to_vec(),
    };
    trigger_tick(&mut seam.app);
    let events = seam.app.evaluate_seams(Instant::now());
    assert_eq!(events, [told(SeamEvent::Waiting, &everyone)]);
    assert_eq!(everyone[0], host);

    let guest = everyone[1];
    place(&seam.app, guest, OUTSIDE, 0.0, Vec3::ZERO);
    disarm(&seam);
    let events = seam.app.evaluate_seams(Instant::now());
    assert_eq!(events, [told(SeamEvent::Cancelled, &[host])]);
}

/// Swap to a level whose `levelLoad` starts what is tagged `opens`, and let it
/// finish. The warnings it drew, by the frame after the swap's they came on.
fn doors_told_of(edit: impl FnOnce(&mut LevelWorld)) -> Vec<usize> {
    let log = LogCapture::start();
    let mut seam = Doorway::loading(|_| ());
    let session = seam.app.session.as_mut().unwrap();
    register_mover_reaction_primitives(
        &mut session.scripting.reaction_registry,
        Default::default(),
        Default::default(),
    );
    seam.deliver(|world| {
        world.data_script = Some(data_script(serde_json::json!([
            { "name": "levelLoad", "primitive": "moverStart", "tag": "opens", "args": {} },
        ])));
        for (door, name) in world
            .kinematic_geometry
            .movers
            .iter_mut()
            .zip(["west", "east"])
        {
            door.name = name.to_owned();
        }
        edit(world);
    });
    seam.finish_frame();
    seam.build_script_vm();
    seam.stand_host(INSIDE);
    seam.evaluate(Instant::now());
    seam.boundary();
    assert_eq!(seam.runs(), DESTINATION);
    let warned = |frame| {
        let lines = log.records().into_iter();
        lines
            .filter(|line| line.level == Level::Warn && line.message.contains("starts a door"))
            .map(|line| {
                assert!(line.message.contains("`east`") && !line.message.contains("`west`"));
                assert!(line.message.contains("`door`") && line.message.contains(DESTINATION));
                frame
            })
            .collect::<Vec<usize>>()
    };
    assert_eq!(warned(0), [0; 0], "the level is not whole yet");
    let mut frames = 0;
    while seam.app.swap_under_way().is_some() {
        assert_eq!(warned(0), [0; 0]);
        seam.app.change_levels();
        frames += 1;
    }
    let told = warned(frames);
    seam.app.change_levels();
    assert_eq!(warned(frames), told, "once");
    told
}

#[test]
fn a_level_load_that_starts_a_door_of_the_seam_warns_once_as_the_level_is_whole() {
    type Edit = fn(&mut LevelWorld);
    let tag: Edit = |world| east_door(world).tags = vec!["opens".into()];
    assert_eq!(doors_told_of(tag).len(), 1);
    let quiet: [(&str, Edit); 3] = [
        ("it starts nothing", |_| ()),
        ("it starts a mover that closes nothing", |world| {
            let mut lift = east_door(world).clone();
            (lift.mover_id, lift.tags) = (9, vec!["opens".into()]);
            lift.sealed_portal_ids.clear();
            world.kinematic_geometry.movers.push(lift);
        }),
        ("the way it opens is inside the seam", |world| {
            east_door(world).tags = vec!["opens".into()];
            world.seam_windows = windows(&[&[MIDDLE, EAST]]);
        }),
    ];
    for (label, edit) in quiet {
        let told = std::panic::catch_unwind(|| doors_told_of(edit));
        assert_eq!(told.expect(label), [0; 0], "{label}");
    }
}

// So the two levels' lamps match on the frame that swaps them, and a level left
// standing looks as it did.
#[test]
fn the_airlocks_lamps_pulse_through_a_wait_and_end_it_at_their_own_brightness() {
    type Ends = fn(&mut Told);
    let ends: [(&str, Ends); 2] = [
        ("ready", |told| told.get_ready(&[])),
        ("cancelled", |told| {
            told.seam.stand_host(OUTSIDE);
            told.play(1);
            assert!(!told.seam.app.seam_transition.wait_open());
        }),
    ];
    for script in documented_lamps().into_iter().chain(airlock_script()) {
        for (end, ends) in ends {
            let lamp_lit = |world: &mut LevelWorld| {
                world.data_script = Some(script.clone());
                world.lights = vec![MapLight {
                    is_dynamic: true,
                    ..map_light("airlock_lamp", [0.0; 3])
                }];
                let mut companions = world.map_entities.iter_mut();
                let door = companions.find(|entity| entity.classname == SEAM_CLASSNAME);
                door.unwrap().tags = vec!["airlock".to_owned()];
            };
            // With no renderer to light, an install places no lights by itself.
            let mut told = Told::listening(Doorway::loading_from(lamp_lit, |app, world| {
                let scripting = &mut app.session.as_mut().unwrap().scripting;
                let ctx = scripting.script_ctx.clone();
                register_sequenced_light_primitives(&mut scripting.sequence_registry, ctx);
                let mut run = begin_install(app, SOURCE, world);
                run_past_map_lights(&mut run, app);
                run.run_all(app);
            }));
            let own = lamp_at(&mut told.seam.app, 1.0);
            assert!(own > 0.0);

            told.seam.stand_host(INSIDE);
            told.play(1);
            assert!(told.seam.app.seam_transition.wait_open());
            let pulse: Vec<f32> = (0..6)
                .map(|tenth| lamp_at(&mut told.seam.app, 1.0 + tenth as f32 * 0.1) / own)
                .collect();
            let dimmest = pulse.iter().copied().fold(f32::MAX, f32::min);
            assert!((0.15..0.5).contains(&dimmest), "{pulse:?}");

            ends(&mut told);
            assert_eq!(told.seam.runs(), SOURCE, "{end}");
            let drawn = lamp_at(&mut told.seam.app, 1.47) / own;
            assert!((drawn - 1.0).abs() < 1e-4, "{end}: {drawn} on its frame");
            let after = lamp_at(&mut told.seam.app, 1.6) / own;
            assert!((after - 1.0).abs() < 1e-4, "{end}: {after} and it stays");
        }
    }
}
