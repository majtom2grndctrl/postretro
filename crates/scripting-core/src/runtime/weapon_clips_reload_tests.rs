// Tests: hot reload of a weapon's `clips` and a player's `arms`. A refused edit
// leaves the live descriptors as they were. `clips` and `arms.placement` apply
// at once; an arms model waits for the next level load, which uploads it.
// See: context/lib/resource_management.md §8.2 (Debug descriptor reload)

use std::fs;

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::weapon_mount_reload_tests::TempModRoot;
use super::*;
use crate::data_descriptors::{ArmsDescriptor, EntityTypeDescriptor, WeaponClips};
use crate::staged_manifest::build_staged_manifest;

const ARMS_DEFERRAL_WARNING: &str = "[Scripting] staged descriptor refresh deferred components.arms for `player`; the installed arms model remains in use until the next level load";
const NEW_ARMS_DEFERRAL_WARNING: &str = "[Scripting] staged descriptor refresh deferred components.arms for `player`; no arms are drawn until the next level load";

const RIFLE: &str = r#"damage: 1, range: 10, resolution: "hitscan", viewmodel: "models/rifle/view.gltf",
    primary: { trigger: "press", recoveryMs: 100, steps: [{ kind: "shot" }] },"#;
const MOVEMENT: &str = "movement: {
    capsule: { radius: 0.4, halfHeight: 0.8, eyeHeight: 0.5 },
    ground: { speed: { walk: 7.0, run: 11.0, crouch: 3.0 }, accel: 10.0, stepHeight: 0.3 },
    air: { forwardSteer: 0.0, accel: 0.7, maxControlSpeed: 0.5, bunnyHop: false, jumps: 0, jumpVelocity: 5.5, jumpCeiling: 0.0 },
    fall: { terminalVelocity: 40.0 } },";

const FIRE: &str = r#"clips: { view: { fire: { clip: "fire" } } }"#;
const OLD_ARMS: &str = r#"arms: { model: "models/old_arms.gltf" }"#;

fn rifle(clips: &str) -> String {
    format!(
        r#"defineEntity({{ canonicalName: "rifle", components: {{ weapon: {{ {RIFLE} {clips} }} }} }})"#
    )
}

fn player(arms: &str) -> String {
    format!(r#"defineEntity({{ canonicalName: "player", components: {{ {MOVEMENT} {arms} }} }})"#)
}

struct Reloads {
    mod_root: TempModRoot,
    ctx: ScriptCtx,
    runtime: ScriptRuntime,
    generation: u64,
}

impl Reloads {
    /// A mod whose first build is installed, models and all.
    fn installed(entities: &[String]) -> Self {
        let ctx = ScriptCtx::new();
        let runtime = ScriptRuntime::new(
            &PrimitiveRegistry::new(),
            &ScriptRuntimeConfig::default(),
            &ctx,
        )
        .unwrap();
        let mut reloads = Self {
            mod_root: TempModRoot::new("weapon_clips"),
            ctx,
            runtime,
            generation: 0,
        };
        reloads.commit(entities);
        reloads.load_level();
        reloads
    }

    fn stage(
        &mut self,
        entities: &[String],
    ) -> (StagedManifestBuildResult, StagedManifestCommitOutcome) {
        fs::write(
            self.mod_root.0.join("start-script.js"),
            format!(
                r#"globalThis.__postretroModManifest = defineMod({{
                    name: "Clips", id: "clips", version: "1", entities: [{}],
                }});"#,
                entities.join(", ")
            ),
        )
        .expect("start script writes");
        self.generation += 1;
        let result = build_staged_manifest(
            &self.mod_root.0,
            self.generation,
            &StagedManifestBuildConfig::default(),
        );
        self.runtime.staged_manifest_lane = Some(StagedManifestBuildLane::new_for_test_latest(
            self.generation,
        ));
        let outcome = self.runtime.commit_staged_manifest_result(
            &result,
            &self.ctx,
            &SequencedPrimitiveRegistry::new(),
        );
        (result, outcome)
    }

    #[track_caller]
    fn commit(&mut self, entities: &[String]) {
        let (result, outcome) = self.stage(entities);
        assert!(
            matches!(outcome, StagedManifestCommitOutcome::Committed { .. }),
            "{outcome:?} {:?}",
            result.diagnostics
        );
    }

    /// A level load: it installs what the last commit deferred.
    #[track_caller]
    fn load_level(&mut self) {
        assert!(
            self.runtime.install_deferred_mesh_descriptors(&self.ctx),
            "something waited for this level load"
        );
    }

    fn descriptors(&self) -> Vec<EntityTypeDescriptor> {
        self.ctx.data_registry.borrow().entities.clone()
    }

    fn named(&self, name: &str) -> EntityTypeDescriptor {
        self.descriptors()
            .into_iter()
            .find(|entity| entity.canonical_name.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("`{name}` is registered"))
    }

    fn clips(&self) -> Option<WeaponClips> {
        self.named("rifle").weapon.unwrap().clips
    }

    /// The live arms' model, and how far up they sit.
    fn arms(&self) -> Option<(String, f32)> {
        let place = |arms: ArmsDescriptor| (arms.model, arms.placement.offset.up);
        self.named("player").arms.map(place)
    }
}

#[test]
fn a_refused_reload_keeps_the_live_clips() {
    let mut reloads = Reloads::installed(&[rifle(FIRE), player(OLD_ARMS)]);
    let live = reloads.descriptors();
    let fire = reloads.clips().unwrap().view.fire.unwrap();
    assert_eq!(fire.clip, "fire");

    let bad_clips = r#"clips: { view: { fire: { clip: "" } } }"#;
    let bad_arms = r#"arms: { model: "models/new_arms.gltf", placement: { offset: {} } }"#;
    for (entities, path) in [
        (
            [rifle(bad_clips), player(OLD_ARMS)],
            "descriptor `rifle`: `components.weapon.clips.view.fire.clip`",
        ),
        (
            [rifle(FIRE), player(bad_arms)],
            "descriptor `player`: `components.arms.placement.offset`",
        ),
    ] {
        let (result, outcome) = reloads.stage(&entities);
        assert!(
            matches!(outcome, StagedManifestCommitOutcome::FailedBuild { .. }),
            "{path}: {outcome:?}"
        );
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(path)),
            "{path}: {:?}",
            result.diagnostics
        );
        assert_eq!(reloads.descriptors(), live, "{path}");
    }

    // The same file, corrected, applies with no level load.
    let renamed = r#"clips: { view: { fire: { clip: "fire_v2" } } }"#;
    reloads.commit(&[rifle(renamed), player(OLD_ARMS)]);
    let fire = reloads.clips().unwrap().view.fire.unwrap();
    assert_eq!(fire.clip, "fire_v2");
    reloads.commit(&[rifle(""), player(OLD_ARMS)]);
    assert_eq!(reloads.clips(), None);
}

/// A charge's wind-up sits in the action, which a live weapon carries, but reloads as
/// `clips` do.
#[test]
fn a_wind_up_edit_applies_at_once() {
    let winding = |clip: &str| {
        let steps = r#"steps: [{ kind: "shot" }]"#;
        rifle(FIRE).replace(
            steps,
            &format!(r#"{steps}, charge: {{ minMs: 0, fullMs: 500, view: {{ clip: "{clip}" }} }}"#),
        )
    };
    let mut reloads = Reloads::installed(&[winding("windup"), player(OLD_ARMS)]);
    let wound = |reloads: &Reloads| {
        let charge = reloads.named("rifle").weapon.unwrap().primary.charge;
        charge.unwrap().view.unwrap().clip
    };
    assert_eq!(wound(&reloads), "windup");
    reloads.commit(&[winding("windup_v2"), player(OLD_ARMS)]);
    assert_eq!(wound(&reloads), "windup_v2");
    assert!(
        !reloads
            .runtime
            .install_deferred_mesh_descriptors(&reloads.ctx),
        "nothing waits for a level load"
    );
}

/// The clips are of the new viewmodel, but the installed one plays what it has of them.
#[test]
fn clips_apply_while_their_viewmodel_waits() {
    let new_view = rifle(r#"clips: { view: { fire: { clip: "fire_v2" } } }"#)
        .replace("models/rifle/view.gltf", "models/rifle/view_v2.gltf");
    let mut reloads = Reloads::installed(&[rifle(FIRE), player("")]);
    let viewmodel = |reloads: &Reloads| reloads.named("rifle").weapon.unwrap().viewmodel;
    let installed = viewmodel(&reloads);
    reloads.commit(&[new_view, player("")]);
    let fire = reloads.clips().unwrap().view.fire.unwrap();
    assert_eq!(fire.clip, "fire_v2");
    assert_eq!(viewmodel(&reloads), installed);
    reloads.load_level();
    let next = viewmodel(&reloads);
    assert_eq!(next.as_deref(), Some("models/rifle/view_v2.gltf"));
}

#[test]
fn arms_placement_applies_and_model_waits() {
    let raised = |model: &str, up: f32| {
        player(&format!(
            r#"arms: {{ model: "{model}", placement: {{ positionFromCenter: {{ up: {up} }} }} }}"#
        ))
    };
    let (old, new) = ("models/old_arms.gltf", "models/new_arms.gltf");
    let mut reloads = Reloads::installed(&[raised(old, 0.0)]);
    assert_eq!(reloads.arms(), Some((old.to_string(), 0.0)));

    let capture = LogCapture::start();
    reloads.commit(&[raised(old, -0.25)]);
    assert_eq!(reloads.arms(), Some((old.to_string(), -0.25)));
    capture.assert_not_logged(Level::Warn, ARMS_DEFERRAL_WARNING);

    // Both edited in one save: each half keeps its own rule.
    reloads.commit(&[raised(new, -0.5)]);
    assert_eq!(reloads.arms(), Some((old.to_string(), -0.5)));
    capture.assert_logged_once(Level::Warn, ARMS_DEFERRAL_WARNING);
    reloads.load_level();
    assert_eq!(reloads.arms(), Some((new.to_string(), -0.5)));

    // The installed arms outlive their block, and new ones wait to upload.
    capture.clear();
    reloads.commit(&[player("")]);
    assert_eq!(reloads.arms(), Some((new.to_string(), -0.5)));
    capture.assert_logged_once(Level::Warn, ARMS_DEFERRAL_WARNING);
    reloads.load_level();
    assert_eq!(reloads.arms(), None);

    capture.clear();
    reloads.commit(&[raised(old, 0.0)]);
    assert_eq!(reloads.arms(), None);
    capture.assert_logged_once(Level::Warn, NEW_ARMS_DEFERRAL_WARNING);
    capture.assert_not_logged(Level::Warn, ARMS_DEFERRAL_WARNING);
    reloads.load_level();
    assert_eq!(reloads.arms(), Some((old.to_string(), 0.0)));

    // A deleted player keeps its installed arms addressable for this level.
    reloads.commit(&[rifle("")]);
    assert_eq!(reloads.arms(), Some((old.to_string(), 0.0)));
    reloads.load_level();
    assert!(
        reloads
            .descriptors()
            .iter()
            .all(|entity| entity.arms.is_none())
    );
}
