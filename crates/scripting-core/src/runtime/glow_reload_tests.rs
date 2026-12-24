// Tests: hot reload of a declared glow. A weapon's applies to live weapons at
// once; a mesh's waits for the next level load, as the rest of `mesh` does.
// See: context/lib/boot_sequence.md §6 (Hot reload)

use postretro_foundation::{GLOW_WHITE, GlowDescriptor, GlowLevel, WeaponGlowDescriptor};

use super::defer_visual_asset_descriptor_refreshes;
use super::viewmodel_motion_reload_tests::Reloads;
use crate::data_descriptors::MeshDescriptor;

fn steady(strength: f32) -> GlowDescriptor {
    GlowDescriptor::Steady(GlowLevel {
        strength,
        color: GLOW_WHITE,
    })
}

#[test]
fn reload_of_a_weapon_glow_reaches_the_live_weapon_at_once() {
    let mut reloads = Reloads::start("", "");
    assert_eq!(reloads.live_rifle().glow, None);
    for strength in [2.0, 0.0] {
        reloads.commit(
            &format!("glow: glow.steady({{ strength: {strength} }}),"),
            "",
        );
        assert_eq!(
            reloads.live_rifle().glow.as_deref(),
            Some(&WeaponGlowDescriptor::Plain(steady(strength)))
        );
    }
    reloads.commit("", "");
    assert_eq!(reloads.live_rifle().glow, None);
}

#[test]
fn reload_of_a_mesh_glow_waits_for_the_next_level_load() {
    let reloads = Reloads::start("", "");
    let base = reloads.committed_entity();
    let prop = |glow| {
        let mut entity = base.clone();
        entity.mesh = Some(MeshDescriptor {
            model: "prop.gltf".to_string(),
            shadow_only: false,
            attachments: Default::default(),
            shadow_bias_scale: 1.0,
            animations: Default::default(),
            default_state: None,
            locomotion: None,
            mounts: None,
            glow,
        });
        entity
    };
    let old = [prop(Some(steady(1.0)))];
    let mut next = vec![prop(Some(steady(2.0)))];
    assert!(defer_visual_asset_descriptor_refreshes(&old, &mut next));
    assert_eq!(next[0], old[0], "the installed glow stays in use");
}
