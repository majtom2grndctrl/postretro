// PNG-derived material dependencies at the real SH base layer, volume and delta cache boundaries.
// See: context/lib/build_pipeline.md §Compiler pipeline

use super::*;
use crate::cache::{CacheKey, StageCache};
use crate::delta_sh_bake::{INDIRECT_DELTA_SH_STAGE_ID, INDIRECT_DELTA_SH_STAGE_VERSION};
use crate::delta_sh_cache::{DeltaShEntryKeyInputs, delta_sh_entry_cache_key};
use crate::probe_reach::ProbeReachScene;
use crate::ray_traversal::TRACER_EPOCH;
use crate::surface_radiance::{
    DEFAULT_BOUNCE_FILL, LayerKeys, LayerPlan, test_layer_key, volume_key,
};
use crate::texel_footprint::NO_EMBEDDED_EMITTERS;

fn paint(room: &Room, name: &str, rgba: [u8; 4]) {
    let path = room.dir.path().join("textures").join(format!("{name}.png"));
    let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), 16, 16);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgba.repeat(256))
        .unwrap();
}

/// The static light's patch-layer key, the gathered id-34 volume's key and
/// two real delta-entry keys. This intentionally small layout exercises
/// spatially distinct entries without baking a second volume.
fn keys(
    room: &Room,
    geometry: &GeometryResult,
    primitives: &[crate::bvh_build::BvhPrimitive],
    materials: Option<&BounceMaterials>,
    delta_version: u32,
) -> Vec<CacheKey> {
    let dims = [5, 1, 1];
    let layout = ProbeGridLayout {
        origin: DVec3::ZERO,
        lattice_min: [0; 3],
        dims,
        cell_size: [1.0; 3],
        far_sentinel: 100.0,
        probe_positions: (0..dims[0])
            .map(|x| DVec3::new(f64::from(x), 0.0, 0.0))
            .collect(),
        validity: vec![1; dims[0] as usize],
    };
    let digests =
        crate::digest::GeometryDigests::of(geometry, crate::digest::GeometryState::PreAtlas)
            .unwrap();
    let layer_keys = LayerKeys::new(geometry, &digests, materials, TRACER_EPOCH);
    let plan = LayerPlan::new(&[room.static_light()], &[1], &NO_EMBEDDED_EMITTERS);
    let mut keys = vec![
        test_layer_key(geometry, primitives, materials, room.static_light(), false),
        volume_key(
            &layer_keys,
            &plan,
            &layout,
            1.0,
            DEFAULT_BOUNCE_FILL,
            TRACER_EPOCH,
            postretro_level_format::probe_depth_tiles::MAX_PROBE_DEPTH_TILES,
        ),
    ];
    let animated = room
        .pipeline
        .lights
        .iter()
        .find(|light| light.animation.is_some())
        .unwrap();
    let unit = unit_radiance_light(animated);
    let reach = ProbeReachScene::new(geometry, primitives).bounce_reach(&unit, materials);
    keys.extend((0..2).map(|cell| {
        delta_sh_entry_cache_key(&DeltaShEntryKeyInputs {
            stage_id: INDIRECT_DELTA_SH_STAGE_ID,
            stage_version: delta_version,
            cell: [cell, 0, 0],
            probe_spacing: 1.0,
            valid_probe_mask: u64::MAX,
            light: &unit,
            reach: &reach,
            tracer_epoch: TRACER_EPOCH,
        })
    }));
    keys
}

fn current_keys(room: &Room, materials: &BounceMaterials) -> Vec<CacheKey> {
    keys(
        room,
        &room.pipeline.geometry,
        &room.pipeline.primitives,
        Some(materials),
        INDIRECT_DELTA_SH_STAGE_VERSION,
    )
}

fn filenames(keys: &[CacheKey]) -> Vec<String> {
    keys.iter().map(CacheKey::as_filename).collect()
}

fn every_key_changes(before: &[CacheKey], after: &[CacheKey]) {
    assert_eq!(before.len(), after.len());
    for (index, (before, after)) in before.iter().zip(after).enumerate() {
        assert_ne!(
            before.as_filename(),
            after.as_filename(),
            "spatial cache entry {index} must re-key"
        );
    }
}

#[test]
fn saturation_and_mean_edits_rekey_every_entry_and_restoring_both_reuses_cache() {
    let room = Room::new();
    let cache = StageCache::new(room.dir.path().join("key-cache")).unwrap();
    let original = current_keys(&room, &room.materials(1.0));
    for key in &original {
        cache.put(key, b"original bake");
    }
    let saturation_only = current_keys(&room, &room.materials(0.5));
    every_key_changes(&original, &saturation_only);

    paint(&room, "bounce/red", [0, 0, 255, 255]);
    let mean_only = current_keys(&room, &room.materials(1.0));
    let combined = current_keys(&room, &room.materials(0.5));
    every_key_changes(&original, &mean_only);
    every_key_changes(&original, &combined);
    every_key_changes(&saturation_only, &combined);
    every_key_changes(&mean_only, &combined);
    for key in &combined {
        cache.put(key, b"combined edit bake");
    }
    // Reverting saturation alone is still the blue mean, so neither stored
    // original nor combined entries may answer the request.
    for key in &mean_only {
        assert!(cache.get(key).is_none());
    }
    paint(&room, "bounce/red", [255, 0, 0, 255]);
    let texture_reverted = current_keys(&room, &room.materials(0.5));
    assert_eq!(filenames(&texture_reverted), filenames(&saturation_only));
    for key in &texture_reverted {
        assert!(
            cache.get(key).is_none(),
            "reverting texture alone still misses"
        );
    }
    let both_reverted = current_keys(&room, &room.materials(1.0));
    assert_eq!(filenames(&both_reverted), filenames(&original));
    for key in &both_reverted {
        assert_eq!(cache.get(key).as_deref(), Some(b"original bake".as_slice()));
    }
}

#[test]
fn every_bvh_texture_mean_in_reach_rekeys_but_unused_names_and_empty_faces_do_not() {
    let mut room = Room::new();
    room.pipeline.geometry.texture_names.names.extend([
        "bounce/mover_only".to_owned(),
        "bounce/fluid_only".to_owned(),
    ]);
    paint(&room, "bounce/mover_only", [64, 128, 32, 255]);
    paint(&room, "bounce/fluid_only", [32, 128, 64, 255]);
    room.assert_bvh_texture_indices();
    let used: std::collections::BTreeSet<u32> = room
        .pipeline
        .primitives
        .iter()
        .map(|primitive| primitive.material_bucket_id)
        .collect();
    let static_face_indices: std::collections::BTreeSet<u32> = room
        .pipeline
        .geometry
        .geometry
        .faces
        .iter()
        .map(|face| face.texture_index)
        .collect();
    assert_eq!(
        used, static_face_indices,
        "the folded static-face set covers every BVH material bucket"
    );
    let baseline = current_keys(&room, &room.materials(1.0));
    assert!(!used.is_empty());
    // The layer key folds the albedo of each patch in the light's reach, so
    // a mean re-keys the layer exactly when some such patch takes it; the
    // delta keys fold the albedo of each triangle in the animated light's
    // reach the same way; the volume key folds every used mean.
    let patches = crate::surface_radiance::PatchSet::build(&room.pipeline.geometry);
    let lit: std::collections::BTreeSet<u32> = patches
        .patches()
        .iter()
        .filter(|patch| light_reaches_point(room.static_light(), patch.centroid))
        .map(|patch| patch.texture_index)
        .collect();
    let animated = room
        .pipeline
        .lights
        .iter()
        .find(|light| light.animation.is_some())
        .unwrap();
    let geometry = &room.pipeline.geometry;
    let delta_lit: std::collections::BTreeSet<u32> =
        ProbeReachScene::new(geometry, &room.pipeline.primitives)
            .light_triangles(&unit_radiance_light(animated), None)
            .iter()
            .map(|triangle| {
                geometry.geometry.faces[geometry.face_of_triangle(triangle.offset)].texture_index
            })
            .collect();
    for index in used {
        let name = &room.pipeline.geometry.texture_names.names[index as usize];
        let path = room.dir.path().join("textures").join(format!("{name}.png"));
        let original_png = std::fs::read(&path).unwrap();
        paint(&room, name, [0, 0, 255, 255]);
        let painted = current_keys(&room, &room.materials(1.0));
        assert_eq!(
            baseline[0].as_filename() != painted[0].as_filename(),
            lit.contains(&index),
            "{name}: the layer re-keys exactly when a patch in reach takes it"
        );
        every_key_changes(&baseline[1..2], &painted[1..2]);
        for (index_in_keys, (before, after)) in baseline[2..].iter().zip(&painted[2..]).enumerate()
        {
            assert_eq!(
                before.as_filename() != after.as_filename(),
                delta_lit.contains(&index),
                "{name}: delta entry {index_in_keys} re-keys exactly when a triangle in reach takes it"
            );
        }
        std::fs::write(path, original_png).unwrap();
        assert_eq!(
            filenames(&baseline),
            filenames(&current_keys(&room, &room.materials(1.0)))
        );
    }
    for name in ["bounce/mover_only", "bounce/fluid_only"] {
        paint(&room, name, [255, 0, 255, 255]);
        assert_eq!(
            filenames(&baseline),
            filenames(&current_keys(&room, &room.materials(1.0))),
            "unused {name} must not re-key SH"
        );
    }
    let mut no_faces = room.pipeline.geometry.clone();
    no_faces.geometry.faces.clear();
    no_faces.face_index_ranges.clear();
    let first = keys(
        &room,
        &no_faces,
        &[],
        Some(&room.materials(1.0)),
        INDIRECT_DELTA_SH_STAGE_VERSION,
    );
    paint(&room, "bounce/red", [0, 255, 0, 255]);
    paint(&room, "bounce/white", [0, 0, 0, 255]);
    let edited = keys(
        &room,
        &no_faces,
        &[],
        Some(&room.materials(1.0)),
        INDIRECT_DELTA_SH_STAGE_VERSION,
    );
    assert_eq!(
        filenames(&first),
        filenames(&edited),
        "empty static-face set ignores every texture edit"
    );
    let saturated = keys(
        &room,
        &no_faces,
        &[],
        Some(&room.materials(0.5)),
        INDIRECT_DELTA_SH_STAGE_VERSION,
    );
    // With no static face there is no patch or reach triangle to read the
    // saturation, so the layer and delta keys keep; the volume key folds it
    // directly.
    assert_eq!(edited[0].as_filename(), saturated[0].as_filename());
    every_key_changes(&edited[1..2], &saturated[1..2]);
    assert_eq!(filenames(&edited[2..]), filenames(&saturated[2..]));
}

#[test]
fn pre_colour_delta_epoch_misses_and_material_dependency_changes_sh_keys() {
    let room = Room::new();
    let materials = room.materials(1.0);
    // The pre-colour indirect delta epoch captured by the baseline; the
    // current stage must have advanced beyond it. The SH base's stages are
    // newer than colour and never had a colour-blind epoch.
    const {
        assert!(
            INDIRECT_DELTA_SH_STAGE_VERSION > 4,
            "colour-aware baker must reject pre-colour epoch 4"
        )
    };
    let current = current_keys(&room, &materials);
    let without_materials = keys(
        &room,
        &room.pipeline.geometry,
        &room.pipeline.primitives,
        None,
        INDIRECT_DELTA_SH_STAGE_VERSION,
    );
    every_key_changes(&current, &without_materials);
    let old_delta_epoch = keys(
        &room,
        &room.pipeline.geometry,
        &room.pipeline.primitives,
        Some(&materials),
        4,
    );
    let cache = StageCache::new(room.dir.path().join("epoch-cache")).unwrap();
    // The SH base keys fix their epochs in their builders; delta exposes the
    // stage epoch as a real input, so exercise its old on-disk entry directly.
    for key in &old_delta_epoch[2..] {
        cache.put(key, b"pre-colour epoch");
    }
    for (old, new) in old_delta_epoch[2..].iter().zip(&current[2..]) {
        assert_ne!(old.as_filename(), new.as_filename());
        assert!(cache.get(new).is_none(), "old delta stage epoch must miss");
        assert_eq!(
            cache.get(old).as_deref(),
            Some(b"pre-colour epoch".as_slice())
        );
    }
}
