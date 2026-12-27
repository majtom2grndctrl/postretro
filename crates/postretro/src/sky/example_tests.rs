// The brief's scripting example, run by the engine in both runtimes and drawn on the host and a client.
// See: context/plans/in-progress/living-sky/index.md (Scripting example; Acceptance, Control)

use std::path::Path;

use postretro_entities::{NamedReaction, ScriptCtx};
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_format::sky::SkySection;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};

use super::app_test_fixtures::HostApp;
use super::state::SkyControls;
use super::test_fixtures::{close, level, limiter, sent};
use crate::netcode::sky_controls_from_wire;

/// The example's reactions, from its level script as a level load runs it.
fn reactions(luau: bool) -> Vec<NamedReaction> {
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/type-tests");
    let (root, script) = if luau {
        (sdk.join("luau/sky"), "maps/rooftop.luau")
    } else {
        (sdk.join("sky"), "maps/rooftop.ts")
    };
    let entry = root.join(script);
    let source = if luau {
        std::fs::read_to_string(&entry).expect("the example reads")
    } else {
        postretro_script_compiler::bundle_entry(&entry).expect("the example bundles")
    };
    let runtime = ScriptRuntime::new(
        &PrimitiveRegistry::new(),
        &ScriptRuntimeConfig::default(),
        &ScriptCtx::new(),
    )
    .expect("script runtime constructs");
    let section = DataScriptSection {
        compiled_bytes: source.into_bytes(),
        source_path: entry.to_string_lossy().into_owned(),
    };
    let reactions = runtime.run_data_script(&section, &root).reactions;
    assert_eq!(reactions.len(), 3, "luau {luau}");
    reactions
}

fn rooftop() -> SkySection {
    level(&[
        ("power", 1.0),
        ("clouds", 1.0),
        ("tower", 1.0),
        ("dust", 0.0),
        ("strike", 0.0),
    ])
}

/// The example's level on a host.
fn host(luau: bool) -> HostApp {
    let mut host = HostApp::new();
    host.load(Some(rooftop()), reactions(luau));
    host
}

fn start_of(host: &HostApp, control: &str) -> f64 {
    let moved = host.record().iter().find(|(name, _)| name == control);
    moved.expect("the control has moved").1.start_time
}

#[test]
fn both_runtimes_give_the_engine_the_same_reactions() {
    assert_eq!(reactions(false), reactions(true));
}

#[test]
fn the_transformer_goes_dark_over_six_seconds() {
    for luau in [false, true] {
        let mut host = host(luau);
        host.fire("transformerDestroyed");
        host.app.dispatch_system_commands();
        host.frames(3.0);
        assert!((host.value("power") - 0.5).abs() < 0.01, "luau {luau}");
        host.frames(3.2);
        assert_eq!(host.value("power"), 0.0);
    }
}

#[test]
fn lightning_strikes_once_and_rests() {
    for luau in [false, true] {
        let mut host = host(luau);
        host.fire("lightning");
        host.app.dispatch_system_commands();
        host.frames(0.2);
        let halfway = host.value("strike");
        assert!((0.4..0.6).contains(&halfway), "luau {luau}: {halfway}");
        host.frames(0.4);
        assert_eq!(host.value("strike"), 0.0);
    }
}

// One reaction moves three controls behind waits. Each lands on the host's
// clock, and a client whose own clock is far from it draws the same.
#[test]
fn the_tower_falls_on_the_hosts_timeline_on_every_peer() {
    const AHEAD: f64 = 512.75;
    for luau in [false, true] {
        let mut host = host(luau);
        let mut client = SkyControls::for_level(&rooftop());
        host.fire("towerFalls");
        host.app.dispatch_system_commands();
        host.frame();
        let falls = start_of(&host, "tower");
        let mut dust = Vec::new();
        for _ in 0..(16 * 60) {
            host.frame();
            if host.record().iter().any(|(name, _)| name == "dust") {
                dust.push(start_of(&host, "dust"));
            }
            let record = postretro_net::wire::decode(&sent(&host.app.presentation.sky_controls));
            let record = sky_controls_from_wire(record.expect("the record decodes"));
            let now = host.time() + AHEAD;
            client.intake_received(Some(record), Some(AHEAD), now);
            let drawn = client.present(now, &limiter(false)).expect("a sky");
            for (control, value) in rooftop().controls.iter().zip(&drawn.values) {
                assert!(close(host.value(&control.name), *value), "{}", control.name);
            }
        }
        dust.dedup();
        let after = |start: f64, seconds: f64| (start - falls - seconds).abs() < 0.07;
        assert_eq!(dust.len(), 2, "the dust rises, then settles");
        assert!(after(dust[0], 0.9), "luau {luau}: {dust:?} from {falls}");
        assert!(after(start_of(&host, "clouds"), 2.5));
        assert!(after(dust[1], 6.0));
        for control in ["tower", "clouds", "dust"] {
            assert_eq!(host.value(control), 0.0, "luau {luau}: {control}");
        }
        assert_eq!(host.value("power"), 1.0);
    }
}
