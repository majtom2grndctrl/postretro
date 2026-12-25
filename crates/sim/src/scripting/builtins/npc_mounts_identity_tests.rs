// Tests: which weapon each of an NPC's composed attachments names.
// See: context/lib/entity_model.md §2 (Weapon mounts)

use super::*;

#[test]
fn each_held_or_holstered_model_names_its_weapon_and_nothing_else_does() {
    let mut rifle = entry("rifle", &[("hand_r", BAKE)]);
    rifle.holstered = Some([("back".to_string(), BAKE.to_string())].into());
    let mut pistol = entry("pistol", &[("hand_r", BAKE_B)]);
    pistol.holstered = Some([("hip".to_string(), BAKE_B.to_string())].into());
    let mut descriptor = npc(Some(vec![
        rifle,
        pistol,
        entry("helmet", &[("head", "models/helmet.gltf")]),
    ]));
    let base = &mut descriptor.mesh.as_mut().unwrap().attachments;
    base.insert("belt".to_string(), "models/belt.gltf".to_string());
    let named = |wielded: &str| -> Vec<(String, Option<String>)> {
        let items = NpcEquipmentItems {
            carried_weapons: vec!["rifle".to_string(), "pistol".to_string()],
            wielded_weapon: Some(wielded.to_string()),
            worn_gear: vec!["helmet".to_string()],
            ..Default::default()
        };
        let mesh = descriptor.mesh.as_ref().unwrap();
        compose_carried_attachments(&descriptor, mesh, Some(&items))
            .into_iter()
            .map(|attachment| (attachment.socket, attachment.weapon))
            .collect()
    };
    let expected = |pairs: &[(&str, Option<&str>)]| -> Vec<(String, Option<String>)> {
        pairs
            .iter()
            .map(|(socket, weapon)| (socket.to_string(), weapon.map(str::to_string)))
            .collect()
    };
    assert_eq!(
        named("rifle"),
        expected(&[
            ("back", None),
            ("belt", None),
            ("hand_r", Some("rifle")),
            ("head", None),
            ("hip", Some("pistol")),
        ])
    );
    assert_eq!(
        named("pistol"),
        expected(&[
            ("back", Some("rifle")),
            ("belt", None),
            ("hand_r", Some("pistol")),
            ("head", None),
        ])
    );
}
