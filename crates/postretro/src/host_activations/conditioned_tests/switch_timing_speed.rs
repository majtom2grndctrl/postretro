// A remote player's reload runs at the speed the host evaluated for that
// player, and its own meter shows the host's samples of it. A speed of 1 is the
// weapon's authored timing on every tick.
// See: context/lib/entity_model.md §5 · context/lib/scripting.md §11 (Adopters)
use super::*;
use postretro_entities::ScriptCtx;
use postretro_foundation::{NumberOrIr, ReloadStyle, WeaponSpeedDescriptor};
use postretro_scripting_core::refresh_plan::{
    apply_descriptor_refresh_plan, plan_descriptor_refresh,
};
use sim::ReloadOutcome;
use sim::weapon_speeds::WeaponSpeeds;
use speed_fixture::{LOADER, SEAT, declare_skills, set_seat_skill, skilled};

const PRESS: u32 = 130;

/// The player's descriptor gains `weapon_speed` and every weapon a four-round
/// magazine reloading over `reload_ms`, through a hot reload on the host. The
/// returned context holds the host's stats, all 0.
fn install(
    fixture: &mut Fixture,
    weapon_speed: Option<WeaponSpeedDescriptor>,
    reload_ms: u32,
    reload_style: ReloadStyle,
) -> ScriptCtx {
    let mut ctx = ScriptCtx::new();
    ctx.registry = fixture.host.clone();
    declare_skills(&mut ctx.slot_table.borrow_mut());
    let mut edited = fixture.descriptors.clone();
    for descriptor in &mut edited {
        if descriptor.movement.is_some() {
            descriptor.weapon_speed = weapon_speed.clone();
        }
        if let Some(weapon) = descriptor.weapon.as_mut() {
            let Some(ammo) = weapon.ammo.as_mut() else {
                panic!("the fixture's weapons hold ammo")
            };
            ammo.magazine = Some(4);
            ammo.reload_ms = Some(reload_ms);
            ammo.reload_style = Some(reload_style);
        }
    }
    {
        let mut registry = fixture.host.borrow_mut();
        let plan = plan_descriptor_refresh(&fixture.descriptors, &edited, &registry);
        apply_descriptor_refresh_plan(&plan, &mut registry).unwrap();
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(edited.clone());
    }
    // The registry stamps life-state ids into what it commits.
    fixture.descriptors = ctx.data_registry.borrow().entities.clone();
    WeaponSpeeds::install(&ctx);
    fixture.host_ctx = Some(ctx.clone());
    let pawn = fixture.host_actors.pawn;
    fixture.host.borrow_mut().bind_pawn_seat(pawn, SEAT);
    edit_host_weapon(fixture, |weapon| weapon.magazine = 0);
    ctx
}

fn edit_host_weapon(fixture: &Fixture, edit: impl FnOnce(&mut WeaponComponent)) {
    let mut registry = fixture.host.borrow_mut();
    let Ok(ComponentValue::Weapon(weapon)) =
        registry.get_component_value_mut(fixture.host_actors.weapon, ComponentKind::Weapon)
    else {
        panic!("the host pawn holds a weapon")
    };
    edit(weapon);
}

/// What the client's meter showed after one tick, and the host's own.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Meters {
    owner: (f32, bool),
    host: (f32, bool),
}

/// Step from the current settled state to tick `until`, pressing what
/// `command` asks for, and record both meters after each tick.
fn run(fixture: &mut Fixture, until: u32, command: impl Fn(u32) -> sim::SimCommand) -> Vec<Meters> {
    (90..until)
        .map(|tick| {
            fixture.step(tick, command(tick));
            let projection = &fixture.projection;
            let host = fixture.host.borrow();
            let weapon = host
                .get_component::<WeaponComponent>(fixture.host_actors.weapon)
                .unwrap();
            Meters {
                owner: (
                    projection
                        .reload_progress
                        .map_or(0.0, |sample| sample.value),
                    projection.reload_active.is_some_and(|sample| sample.value),
                ),
                host: weapon.reload_state(),
            }
        })
        .collect()
}

fn reload_at(press: u32) -> impl Fn(u32) -> sim::SimCommand {
    move |tick| {
        let mut command = neutral();
        command.reload = tick == press;
        command
    }
}

/// Host ticks from the reload's start to each delivery of `outcome`.
fn ticks_after_start(fixture: &Fixture, wanted: impl Fn(ReloadOutcome) -> bool) -> Vec<u32> {
    let starts: Vec<_> = fixture
        .reloads
        .iter()
        .filter(|(_, _, outcome)| *outcome == ReloadOutcome::Started)
        .collect();
    let [(started, _, _)] = starts[..] else {
        panic!("one press starts one reload: {:?}", fixture.reloads)
    };
    fixture
        .reloads
        .iter()
        .filter(|(_, _, outcome)| wanted(*outcome))
        .map(|(tick, _, _)| tick - started)
        .collect()
}

#[test]
fn remote_reload_runs_composed_and_meter_follows() {
    // (style, authored, the ticks after the start on which rounds land). The
    // start tick counts, so 600 ms lands 35 ticks after it.
    let cases: [(ReloadStyle, u32, &[u32]); 2] = [
        (ReloadStyle::Magazine, 900, &[35]),
        (ReloadStyle::PerShell, 300, &[11, 23, 35, 47]),
    ];
    for link in [LinkConfig::perfect(), mandated_link()] {
        for (style, reload_ms, landed) in cases {
            let mut fixture = Fixture::with_switch_timing(50, 50, link);
            let ctx = install(&mut fixture, skilled(), reload_ms, style);
            set_seat_skill(&ctx, SEAT, LOADER, 0.5);
            let meters = run(&mut fixture, PRESS + 120, reload_at(PRESS));

            let per_shell = style == ReloadStyle::PerShell;
            let rounds = ticks_after_start(&fixture, |outcome| match outcome {
                ReloadOutcome::ShellLoaded => per_shell,
                ReloadOutcome::Completed { transferred } => !per_shell && transferred == 4,
                _ => false,
            });
            assert_eq!(rounds, landed, "{style:?}");
            assert_eq!(fixture.ammo(), 4);

            // Every value the client showed is one the host was at, in the
            // host's order, up to the endpoints the feedback stream adds.
            let hosts: Vec<f32> = meters.iter().map(|meter| meter.host.0).collect();
            let mut shown: Vec<f32> = meters.iter().map(|meter| meter.owner.0).collect();
            shown.dedup();
            shown.retain(|progress| *progress > 0.0 && *progress < 1.0);
            let mut at = 0;
            for progress in &shown {
                at += hosts[at..]
                    .iter()
                    .position(|host| host == progress)
                    .unwrap_or_else(|| panic!("{style:?}: {progress} is no later host sample"));
            }
            assert!(shown.len() > 8, "{style:?}: only {shown:?}");
            assert!(meters.iter().any(|meter| meter.owner.1));
            assert_eq!(meters.last().unwrap().owner, (0.0, false), "{style:?}");
        }
    }
}

#[test]
fn speeds_at_one_change_no_tick() {
    let one = || Some(NumberOrIr::Literal(1.0));
    let entries = |switch, reload| {
        Some(WeaponSpeedDescriptor {
            switch,
            reload,
            attack: None,
        })
    };
    for link in [LinkConfig::perfect(), mandated_link()] {
        let trace = |weapon_speed| {
            let mut fixture = Fixture::with_switch_timing(100, 200, link);
            let installs = fixture.receive.as_ref().unwrap().control_installs;
            let _ctx = install(&mut fixture, weapon_speed, 500, ReloadStyle::PerShell);
            let meters = run(&mut fixture, PRESS + 260, |tick| match tick {
                PRESS => reload_at(PRESS)(tick),
                240 => selecting(1),
                300 => selecting(0),
                _ => neutral(),
            });
            // The client switched at the speed the host sent it on joining,
            // which the new weapons' rows did not say again.
            let receive = fixture.receive.as_ref().unwrap();
            assert!(receive.control_installs > installs);
            assert_eq!(fixture.client_switch_speed(), 1.0);
            let [joined, .., rows] = &receive.received_tuning[..] else {
                panic!("a whole payload, then the new rows")
            };
            let [joined, rows] =
                [joined, rows].map(|sent| String::from_utf8(sent.clone()).unwrap());
            assert!(joined.contains("\"weapon_switch_speed\":1.0"));
            assert!(!rows.contains("weapon_switch_speed"));
            let reloads: Vec<_> = fixture
                .reloads
                .iter()
                .map(|(tick, _, outcome)| (*tick, *outcome))
                .collect();
            (
                fixture.host_selection_changes(),
                ticks_after_start(&fixture, |outcome| outcome == ReloadOutcome::ShellLoaded),
                reloads,
                meters,
            )
        };
        let omitted = trace(None);
        // 100 ms lowers for six ticks; 500 ms loads a shell every thirty, the
        // reload still running when the first switch takes the weapon away.
        assert_eq!(omitted.0, [(245, 1), (305, 0)]);
        assert_eq!(omitted.1[..2], [29, 59]);
        for (authored, weapon_speed) in [
            ("an empty block", entries(None, None)),
            ("literal 1", entries(one(), one())),
            ("a stat at speed 1", skilled()),
        ] {
            assert_eq!(trace(weapon_speed), omitted, "{authored}");
        }
    }
}
