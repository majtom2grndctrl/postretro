// A remote player's reload runs at the speed the host evaluated for that
// player, and its own meter shows the host's samples of it. A speed of 1 is the
// weapon's authored timing on every tick.
// See: context/lib/entity_model.md §5 · context/lib/scripting.md §11 (Adopters)
use super::*;
use postretro_entities::{
    ReplicationScope, ScriptCtx, SlotOwnership, SlotRecord, SlotSchema, SlotType, SlotValue,
};
use postretro_foundation::{
    IrNode, IrValue, NumberOrIr, ReloadStyle, Seat, WeaponResource, WeaponSpeedDescriptor,
};
use postretro_scripting_core::refresh_plan::{
    apply_descriptor_refresh_plan, plan_descriptor_refresh,
};
use sim::ReloadOutcome;
use sim::weapon_speeds::WeaponSpeeds;

const HANDS: &str = "skills.quickHands";
const LOADER: &str = "skills.quickReload";
const PRESS: u32 = 130;
const SEAT: Seat = Seat(1);

/// `read(slot).plus(1)`.
fn skill(name: &str) -> Option<NumberOrIr> {
    Some(NumberOrIr::Ir(IrNode::Add {
        a: Box::new(IrNode::Input {
            name: name.to_string(),
            owner: None,
        }),
        b: Box::new(IrNode::Const {
            value: IrValue::Number(1.0),
        }),
    }))
}

fn skilled() -> Option<WeaponSpeedDescriptor> {
    Some(WeaponSpeedDescriptor {
        switch: skill(HANDS),
        reload: skill(LOADER),
    })
}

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
    for name in [HANDS, LOADER] {
        let record = SlotRecord::new(SlotSchema {
            slot_type: SlotType::Number,
            default: Some(SlotValue::Number(0.0)),
            range: None,
            persist: false,
            readonly: false,
            ownership: SlotOwnership::Mod,
            network: ReplicationScope::None,
            per_owner: true,
            accumulate: None,
        });
        let mut table = ctx.slot_table.borrow_mut();
        table.insert(name.to_string(), record).unwrap();
    }
    let mut edited = fixture.descriptors.clone();
    for descriptor in &mut edited {
        if descriptor.movement.is_some() {
            descriptor.weapon_speed = weapon_speed.clone();
        }
        if let Some(weapon) = descriptor.weapon.as_mut() {
            let Some(WeaponResource::Ammo(ammo)) = weapon.resource.as_mut() else {
                panic!("the fixture's weapons hold ammo")
            };
            ammo.magazine = 4;
            ammo.reload_ms = reload_ms;
            ammo.reload_style = reload_style;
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
    fixture.descriptors = edited;
    WeaponSpeeds::install(&ctx);
    let pawn = fixture.host_actors.pawn;
    fixture.host.borrow_mut().bind_pawn_seat(pawn, SEAT);
    edit_host_weapon(fixture, |weapon| weapon.magazine = 0);
    ctx
}

fn set_skill(ctx: &ScriptCtx, name: &str, value: f32) {
    ctx.slot_table
        .borrow_mut()
        .get_mut(name)
        .unwrap()
        .set_per_seat_value(SEAT, SlotValue::Number(value));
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
            set_skill(&ctx, LOADER, 0.5);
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
    let entries = |switch, reload| Some(WeaponSpeedDescriptor { switch, reload });
    for link in [LinkConfig::perfect(), mandated_link()] {
        let trace = |weapon_speed| {
            let mut fixture = Fixture::with_switch_timing(100, 200, link);
            let _ctx = install(&mut fixture, weapon_speed, 500, ReloadStyle::PerShell);
            let meters = run(&mut fixture, PRESS + 260, |tick| match tick {
                PRESS => reload_at(PRESS)(tick),
                240 => selecting(1),
                300 => selecting(0),
                _ => neutral(),
            });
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
