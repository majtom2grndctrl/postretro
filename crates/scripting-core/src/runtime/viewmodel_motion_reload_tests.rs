// Tests: hot reload of a viewmodel motion profile and of switch durations. An
// edit reaches the committed descriptors and mod default at once, and a switch
// in progress keeps the duration it began with.
// See: context/lib/boot_sequence.md §6 (Hot reload)

use std::fs;
use std::path::Path;

use postretro_entities::Transform;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::provenance::{
    DescriptorComponentKind, DescriptorProvenance, DescriptorSpawnPath,
};
use postretro_entities::registry::EntityId;
use postretro_foundation::{ViewmodelMotionDescriptor, ViewmodelMotionGroup};

use super::weapon_mount_reload_tests::TempModRoot;
use super::*;
use crate::staged_manifest::build_staged_manifest;

/// Build a mod with one rifle in `mod_root`: `weapon` holds extra weapon
/// fields, `manifest` extra manifest fields.
fn build(
    mod_root: &Path,
    generation: u64,
    weapon: &str,
    manifest: &str,
) -> crate::staged_manifest::StagedManifestBuildResult {
    fs::write(
        mod_root.join("start-script.js"),
        format!(
            r#"globalThis.__postretroModManifest = defineMod({{
                name: "Motion", id: "motion", version: "1", {manifest}
                entities: [defineEntity({{ canonicalName: "rifle", components: {{ weapon: {{
                    damage: 1, range: 10, resolution: "hitscan", {weapon}
                    primary: {{ trigger: "press", recoveryMs: 100, steps: [{{ kind: "shot" }}] }},
                }} }} }})],
            }});"#
        ),
    )
    .expect("start script writes");
    build_staged_manifest(mod_root, generation, &StagedManifestBuildConfig::default())
}

/// A world whose live rifle, built from the first commit, is mid-lower.
pub(super) struct Reloads {
    mod_root: TempModRoot,
    ctx: ScriptCtx,
    runtime: ScriptRuntime,
    generation: u64,
    rifle: EntityId,
}

impl Reloads {
    pub(super) fn start(weapon: &str, manifest: &str) -> Self {
        let ctx = ScriptCtx::new();
        let runtime = ScriptRuntime::new(
            &PrimitiveRegistry::new(),
            &ScriptRuntimeConfig::default(),
            &ctx,
        )
        .unwrap();
        let rifle = ctx.registry.borrow_mut().spawn(Transform::default());
        let mut reloads = Self {
            mod_root: TempModRoot::new("viewmodel_motion"),
            ctx,
            runtime,
            generation: 0,
            rifle,
        };
        reloads.commit(weapon, manifest);

        let descriptor = reloads.committed_rifle();
        let mut live = WeaponComponent::from_descriptor_with_canonical(&descriptor, Some("rifle"));
        live.state = WieldableState::Lowering;
        live.state_total_ms = 150;
        live.state_remaining_ms = 90;
        live.state_elapsed_sub_ms = 0.5;
        let mut registry = reloads.ctx.registry.borrow_mut();
        registry.set_component(rifle, live).unwrap();
        registry
            .set_component(
                rifle,
                DescriptorProvenance {
                    canonical_name: "rifle".to_string(),
                    owned_components: [DescriptorComponentKind::Weapon].into_iter().collect(),
                    map_overrides: Default::default(),
                    spawn_path: DescriptorSpawnPath::DefaultWeapon,
                },
            )
            .unwrap();
        drop(registry);
        reloads
    }

    pub(super) fn commit(&mut self, weapon: &str, manifest: &str) {
        self.generation += 1;
        let result = build(&self.mod_root.0, self.generation, weapon, manifest);
        self.runtime.staged_manifest_lane = Some(StagedManifestBuildLane::new_for_test_latest(
            self.generation,
        ));
        let outcome = self.runtime.commit_staged_manifest_result(
            &result,
            &self.ctx,
            &SequencedPrimitiveRegistry::new(),
        );
        assert!(
            matches!(outcome, StagedManifestCommitOutcome::Committed { .. }),
            "{outcome:?} {:?}",
            result.diagnostics
        );
    }

    /// A level load: it installs what the last commit deferred.
    pub(super) fn load_level(&mut self) {
        assert!(self.runtime.install_deferred_mesh_descriptors(&self.ctx));
    }

    pub(super) fn committed_entity(&self) -> crate::data_descriptors::EntityTypeDescriptor {
        self.ctx.data_registry.borrow().entities[0].clone()
    }

    pub(super) fn committed_rifle(&self) -> crate::data_descriptors::WeaponDescriptor {
        self.ctx.data_registry.borrow().entities[0]
            .weapon
            .clone()
            .expect("the rifle is a weapon")
    }

    pub(super) fn live_rifle(&self) -> WeaponComponent {
        self.ctx
            .registry
            .borrow()
            .get_component::<WeaponComponent>(self.rifle)
            .unwrap()
            .clone()
    }

    fn assert_lower_runs_on(&self) {
        let live = self.live_rifle();
        assert_eq!(live.state, WieldableState::Lowering);
        assert_eq!((live.state_total_ms, live.state_remaining_ms), (150, 90));
        assert_eq!(live.state_elapsed_sub_ms, 0.5);
    }
}

fn lowered_off() -> Option<ViewmodelMotionDescriptor> {
    Some(ViewmodelMotionDescriptor {
        lowered: Some(ViewmodelMotionGroup::Off),
        ..Default::default()
    })
}

#[test]
fn reload_of_a_weapon_motion_profile_commits_it_and_leaves_the_running_lower() {
    let mut reloads = Reloads::start("", "");
    assert_eq!(reloads.committed_rifle().viewmodel_motion, None);

    reloads.commit("viewmodelMotion: { lowered: false },", "");
    assert_eq!(reloads.committed_rifle().viewmodel_motion, lowered_off());
    reloads.assert_lower_runs_on();

    reloads.commit("", "");
    assert_eq!(reloads.committed_rifle().viewmodel_motion, None);
    reloads.assert_lower_runs_on();
}

#[test]
fn reload_of_switch_durations_leaves_the_running_lower() {
    let mut reloads = Reloads::start("", "");

    reloads.commit("lowerMs: 900, raiseMs: 900,", "");
    let live = reloads.live_rifle();
    assert_eq!((live.lower_ms, live.raise_ms), (900, 900));
    reloads.assert_lower_runs_on();
}

#[test]
fn reload_of_the_mod_motion_default_commits_it_and_leaves_the_running_lower() {
    let mut reloads = Reloads::start("", "");
    let committed = |reloads: &Reloads| reloads.ctx.data_registry.borrow().default_viewmodel_motion;
    assert_eq!(committed(&reloads), None);

    reloads.commit("", "defaultViewmodelMotion: { lowered: false },");
    assert_eq!(committed(&reloads), lowered_off());
    reloads.assert_lower_runs_on();

    reloads.commit("", "");
    assert_eq!(committed(&reloads), None, "omission clears the default");
    reloads.assert_lower_runs_on();
}
