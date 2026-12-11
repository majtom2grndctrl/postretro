// The dev mod's attack-mode content: its HUD reads the mode facts.
// See: context/lib/entity_model.md §Components (Attack modes)

// The dev HUD's mode label, the facts' first reader, sits under the weapon's
// name and shows only while a modal weapon is in hand.
#[test]
fn dev_hud_reads_the_mode_label() {
    let manifest = crate::startup::fluids_swim_surface_tests::dev_manifest();
    let tree = manifest
        .ui_trees
        .iter()
        .find(|tree| tree.name == "hud.ammo")
        .expect("the dev mod registers its ammo readout");
    let root = serde_json::to_value(&tree.tree.root).unwrap();
    let rows = root["children"].as_array().unwrap();
    assert_eq!(rows[0]["bind"]["slot"], "player.weapon.current");
    assert_eq!(rows[1]["bind"]["slot"], "player.weapon.modeLabel");
    assert_eq!(rows[1]["visibleWhen"]["slot"], "player.weapon.modeIndex");
}
