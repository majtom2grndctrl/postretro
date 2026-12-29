// Swings timed by the clips of the host's own viewmodel: what a joined client
// runs on, whatever its copy of the model says, and what a reload that points a
// strike at another clip does to a swing on both peers.
// See: context/lib/entity_model.md §Components (Weapon activations)

use super::super::switch_timing::speed_fixture::{SpeedJoin, equip};
use super::*;
use postretro_foundation::{LiveStrike, StrikeTiming, UNIT_SPEED_THOUSANDTHS};
use postretro_scripting_core::refresh_plan::{
    apply_descriptor_refresh_plan, plan_descriptor_refresh,
};
use postretro_sim::scripting_systems::hit_zones::HitZoneStore;
use postretro_sim::sim::strike_timings::{install_strike_timings, test_models::add_model};

const VIEW: &str = "models/blade/view.gltf";
const SLOT: &str = "switch-origin";
const START: u32 = 200;
/// Longer than the slowest resend takes to arrive.
const CHAIN_MS: (u32, u32) = (3000, 6000);

/// A clip's name, length and `hit` span, in milliseconds.
type Clip = (&'static str, u32, (u32, u32));
const SLASH: Clip = ("slash", 3000, (2000, 2500));
/// The same numbers under another name.
const TWIN: Clip = ("twin", 3000, (2000, 2500));
const CLEAVE: Clip = ("cleave", 3500, (1500, 2900));
/// Ends its span after the chain opens.
const LATE: Clip = ("late", 4000, (2000, 3500));

fn models(clips: &[Clip]) -> HitZoneStore {
    let seconds = |ms: u32| ms as f32 / 1000.0;
    let clips: Vec<_> = clips
        .iter()
        .map(|&(name, length, (start, end))| {
            let hit = Some((seconds(start), Some(seconds(end))));
            (name, seconds(length), hit)
        })
        .collect();
    let mut models = HitZoneStore::new();
    add_model(&mut models, VIEW, 1, &clips);
    models
}

/// Two strikes that author no numbers, the first on `clip`.
fn seen(clip: &str) -> WeaponDescriptor {
    let strike = |name: &str, clip: &str| {
        json!({
            "kind": "strike", "name": name, "arc": 100, "view": { "clip": clip },
            "chain": { "startMs": CHAIN_MS.0, "endMs": CHAIN_MS.1 },
        })
    };
    let mut blade = blade(json!({
        "trigger": "press", "recoveryMs": 700, "steps": [strike("one", clip), strike("two", "slash")],
    }));
    blade.viewmodel = Some(VIEW.to_string());
    blade
}

fn timing((_, swing_ms, window_ms): Clip) -> StrikeTiming {
    StrikeTiming {
        swing_ms,
        window_ms,
        chain_ms: Some(CHAIN_MS),
    }
}

/// A joined client whose host timed the first strike by `clip`, and has told it.
fn joined(link: LinkConfig, clip: Clip, host_models: &HitZoneStore) -> Fixture {
    let edit: fn(&mut [postretro_entities::EntityTypeDescriptor]) = match clip.0 {
        "late" => |kinds| arm(kinds, SLOT, seen("late")),
        _ => |kinds| arm(kinds, SLOT, seen("slash")),
    };
    let join = SpeedJoin {
        edit: Some(edit),
        ..Default::default()
    };
    let mut fixture = Fixture::with_switch_stat_join([equip(0, 0); 4], link, join);
    install_strike_timings(fixture.host_ctx.as_ref().unwrap(), Some(host_models));
    fixture.idle(90, START - 90);
    fixture
}

impl Fixture {
    /// Point the host's first strike at `clip`, as a hot reload commits it.
    fn reload_onto(&mut self, clip: Clip, models: &HitZoneStore) {
        let mut reloaded = self.descriptors.clone();
        arm(&mut reloaded, SLOT, seen(clip.0));
        // This alone ends a swing under way, whatever it changes.
        let plan = plan_descriptor_refresh(&self.descriptors, &reloaded, &self.host.borrow());
        apply_descriptor_refresh_plan(&plan, &mut self.host.borrow_mut()).unwrap();
        self.time_by(clip, models);
    }

    /// The part of a reload onto `clip` that times the host's strikes.
    fn time_by(&mut self, clip: Clip, models: &HitZoneStore) {
        arm(&mut self.descriptors, SLOT, seen(clip.0));
        let ctx = self.host_ctx.as_ref().unwrap();
        ctx.data_registry
            .borrow_mut()
            .replace_entity_types(self.descriptors.clone());
        install_strike_timings(ctx, Some(models));
    }

    fn tunings(&self) -> usize {
        self.receive.as_ref().unwrap().received_tuning.len()
    }

    /// Whether the host's and the client's weapon each run an activation.
    fn swinging(&self) -> [bool; 2] {
        [
            (&self.host, self.host_actors.weapon),
            (&self.local, self.local_actors.weapon),
        ]
        .map(|(registry, weapon)| {
            let registry = registry.borrow();
            let weapon = registry.get_component::<WeaponComponent>(weapon).unwrap();
            weapon.state.activation_cursor().is_some()
        })
    }

    /// Both peers ran `tick`'s press as `strike`, timed by `clip`.
    #[track_caller]
    fn assert_ran(&self, tick: u32, client: LiveStrike, strike: u8, clip: Clip) {
        let ticks = timing(clip).ticks(UNIT_SPEED_THOUSANDTHS, 60, strike == 0);
        assert_eq!((client.index, client.ticks), (strike, ticks), "on {tick}");
        assert_eq!(self.accepted(primary(tick)), 1, "started on {tick}");
        let window = (tick + ticks.window_first, tick + ticks.window_last);
        assert_eq!(client.window(), window);
        assert_eq!(self.host_window(primary(tick)), window);
    }
}

fn swing(fixture: &mut Fixture, tick: u32) -> LiveStrike {
    fixture.step(tick, press());
    fixture.client_strike()
}

// Pinned ordering P28.
#[test]
fn conditioned_melee_reload_onto_a_longer_clip_cuts_both_swings_and_times_the_next() {
    for link in links() {
        let models = models(&[SLASH, CLEAVE]);
        let mut fixture = joined(link, SLASH, &models);
        let before = fixture.tunings();
        let first = swing(&mut fixture, START);
        assert_eq!(first.window(), (START + 120, START + 150), "fixture");
        fixture.idle(START + 1, 49);
        assert_eq!(fixture.swinging(), [true; 2], "fixture: both mid-swing");

        fixture.reload_onto(CLEAVE, &models);
        assert_eq!(
            fixture.swinging(),
            [false, true],
            "the host's is cut at once"
        );
        fixture.idle(START + 50, 60);
        assert_eq!(fixture.swinging(), [false; 2], "the client's by the resend");
        assert_eq!(fixture.tunings(), before + 1, "sent once");

        // Where the cut combo would have continued with its second strike.
        let next = START + 190;
        fixture.idle(START + 110, 80);
        let second = swing(&mut fixture, next);
        fixture.idle(next + 1, 260);
        fixture.assert_ran(next, second, 0, CLEAVE);
        assert_eq!(fixture.declared_strikes(), [(START, 0), (next, 0)]);
    }
}

#[test]
fn conditioned_melee_clip_with_the_same_numbers_resends_nothing_and_cuts_nobody() {
    for link in links() {
        let models = models(&[SLASH, TWIN]);
        let mut fixture = joined(link, SLASH, &models);
        let before = fixture.tunings();
        swing(&mut fixture, START);
        fixture.idle(START + 1, 49);
        fixture.time_by(TWIN, &models);
        fixture.idle(START + 50, 60);
        assert_eq!(fixture.swinging(), [true; 2], "the same numbers");
        assert_eq!(fixture.tunings(), before);
    }
}

// Pinned ordering P29.
#[test]
fn conditioned_melee_client_with_a_longer_clip_swings_on_the_hosts_ticks() {
    for link in links() {
        let mut fixture = joined(link, SLASH, &models(&[SLASH]));
        // The client's own copy of the clip lasts twice as long. Its table says
        // so, and its weapon does not read it.
        let ctx = &fixture.receive.as_ref().unwrap().ctx;
        ctx.owner_slot_writes_enabled.set(false);
        let mut kinds = fixture.receive.as_ref().unwrap().client_descriptors.clone();
        arm(&mut kinds, SLOT, seen("slash"));
        ctx.data_registry.borrow_mut().replace_entity_types(kinds);
        let longer = models(&[("slash", 6000, (4000, 5000))]);
        install_strike_timings(ctx, Some(&longer));
        let own = fixture.local.borrow().strike_timings().rows()[0].timing;
        assert_eq!((own.swing_ms, own.window_ms), (6000, (4000, 5000)));

        let first = swing(&mut fixture, START);
        let opens = first.ticks.chain.expect("it chains").opens;
        fixture.idle(START + 1, opens - 1);
        let second = swing(&mut fixture, START + opens);
        fixture.idle(START + opens + 1, 260);
        fixture.assert_ran(START, first, 0, SLASH);
        fixture.assert_ran(START + opens, second, 1, SLASH);
        assert_eq!(fixture.swinging(), [false; 2], "both ended");
    }
}

#[test]
fn conditioned_melee_span_that_outlasts_the_chains_opening_times_both_peers_alike() {
    for link in links() {
        let mut fixture = joined(link, LATE, &models(&[SLASH, LATE]));
        let first = swing(&mut fixture, START);
        // The chain opens at 3000 ms, tick 180, and the span ends on tick 210.
        assert_eq!(first.ticks.chain.expect("it chains").opens, 211);
        fixture.idle(START + 1, 204);
        fixture.step(START + 205, press());
        fixture.idle(START + 206, 5);
        fixture.step(START + 211, neutral());
        let second = fixture.client_strike();
        fixture.idle(START + 212, 260);
        fixture.assert_ran(START, first, 0, LATE);
        fixture.assert_ran(START + 211, second, 1, SLASH);
        assert_eq!(fixture.declared_strikes(), [(START, 0), (START + 211, 1)]);
    }
}
