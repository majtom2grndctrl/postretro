// Texture-stage bake tests.
// See: context/lib/build_pipeline.md §Compiler pipeline

use super::*;
use crate::coloured_bounce_test_fixtures::{shared_name_room_map, write_texture, write_textures};
use crate::texture_mips::probe_test_metrics as metrics;
use postretro_level_format::environment_volumes::EnvironmentVolumesSection;
use postretro_level_format::kinematic_geometry::KinematicGeometrySection;
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_level_format::{SectionId, read_container, read_section_data};
use postretro_test_log_capture::LogCapture;
use std::collections::BTreeSet;

fn no_materials_toml() -> MaterialsToml {
    MaterialsToml::empty(Path::new("materials.toml").to_path_buf())
}

#[test]
fn material_stage_rejects_bad_saturation_before_baking_any_texture() {
    let root = tempfile::tempdir().unwrap();
    let textures = root.path().join("textures");
    std::fs::create_dir_all(textures.join("panels")).unwrap();
    image::RgbaImage::from_pixel(2, 2, image::Rgba([200, 40, 20, 255]))
        .save(textures.join("panels/red.png"))
        .unwrap();
    let prm_root = root.path().join("materials");
    for names in [Vec::new(), vec!["panels/red".to_owned()]] {
        for saturation in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
            let error = bake_world_materials_at(
                &names,
                &TextureIndex::of_root(&textures),
                &SurfaceClasses::default(),
                &prm_root,
                no_materials_toml(),
                saturation,
            )
            .err()
            .expect("invalid saturation must fail the material stage");
            assert!(error.to_string().contains("saturation"));
            assert!(
                !prm_root.exists(),
                "no sidecar is written before validation"
            );
        }
    }
    bake_world_materials_at(
        &["panels/red".to_owned()],
        &TextureIndex::of_root(&textures),
        &SurfaceClasses::default(),
        &prm_root,
        no_materials_toml(),
        1.0,
    )
    .unwrap();
    assert!(
        prm_root.exists(),
        "the same names bake at a valid saturation"
    );
}

#[test]
fn material_stage_gives_a_texture_the_same_mean_whatever_its_neighbours() {
    let root = tempfile::tempdir().unwrap();
    let textures = root.path().join("textures");
    let paint = |name: &str, pixel: fn(u32) -> [u8; 4]| {
        let path = textures.join(format!("{name}.png"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        image::RgbaImage::from_fn(4, 4, |x, _| image::Rgba(pixel(x)))
            .save(path)
            .unwrap();
    };
    paint("panels/shared", |x| {
        if x < 2 {
            [200, 40, 20, 255]
        } else {
            [30, 90, 210, 255]
        }
    });
    paint("panels/red", |_| [255, 0, 0, 255]);
    paint("panels/green", |_| [0, 255, 0, 255]);
    paint("panels/glow_blue", |_| [0, 0, 255, 255]);
    paint("panels/glow_blue_e", |x| {
        if x == 0 { [255; 4] } else { [0, 0, 0, 255] }
    });
    // Two maps sharing one baked root: the first bakes the shared texture
    // cold, the second reuses its sidecar amid different neighbours.
    let prm_root = root.path().join("materials");
    let first_names = ["panels/shared", "panels/red"].map(str::to_owned);
    let second_names = [
        "panels/green",
        "panels/glow_blue",
        "panels/missing",
        "panels/shared",
    ]
    .map(str::to_owned);
    let first = bake_world_materials_at(
        &first_names,
        &TextureIndex::of_root(&textures),
        &SurfaceClasses::default(),
        &prm_root,
        no_materials_toml(),
        1.0,
    )
    .unwrap();
    let second = bake_world_materials_at(
        &second_names,
        &TextureIndex::of_root(&textures),
        &SurfaceClasses::default(),
        &prm_root,
        no_materials_toml(),
        1.0,
    )
    .unwrap();
    let albedo = |stage: &MaterialStageResult, index: u32| {
        stage
            .bounce_materials
            .resolved_albedo(index)
            .map(|albedo| albedo.to_array().map(f32::to_bits))
    };
    let shared = albedo(&first, 0).expect("shared texture resolves");
    assert_eq!(albedo(&second, 3), Some(shared), "same mean in both maps");
    for (stage, index) in [(&first, 1), (&second, 0), (&second, 1)] {
        assert_ne!(albedo(stage, index), Some(shared), "neighbours differ");
    }
    assert_eq!(albedo(&second, 2), None);
}

// A name shared by a world face and a fluid face, and a mover-only name,
// each bake once in the material stage; the fluid tail holds only the
// fluid-only name; the byte report charges every bundle once.
#[test]
fn pipeline_bakes_shared_and_mover_names_once_and_tails_only_fluid_only_names() {
    let root = tempfile::tempdir().unwrap();
    write_textures(root.path());
    write_texture(root.path(), "lift", [40, 160, 40]);
    std::fs::create_dir(root.path().join("maps")).unwrap();
    let map = root.path().join("maps/shared.map");
    std::fs::write(&map, shared_name_room_map()).unwrap();
    let output = root.path().join("shared.prl");
    let path = |path: &Path| path.to_string_lossy().into_owned();
    let args = crate::parse_args_from(
        [
            path(&map),
            "-o".to_owned(),
            path(&output),
            "--baked-root".to_owned(),
            path(&root.path().join("baked")),
            "--no-cache".to_owned(),
            "--jobs".to_owned(),
            "1".to_owned(),
            "--lightmap-density".to_owned(),
            "0.25".to_owned(),
        ]
        .into_iter(),
    )
    .unwrap();
    let logs = LogCapture::start();
    let started = std::time::Instant::now();
    let reporter: std::sync::Arc<dyn crate::reporter::Reporter> = std::sync::Arc::new(
        crate::reporter::PlainReporter::new(started, crate::logger::LogSink::default()),
    );
    let (result, observed) = metrics::observe(|| {
        crate::pipeline::run(
            &args,
            None,
            started,
            reporter,
            std::sync::Arc::new(crate::governor::Governor::new(1, false)),
        )
    });
    result.expect("fixture compiles");

    let mut reader = std::io::Cursor::new(std::fs::read(&output).unwrap());
    let metadata = read_container(&mut reader).unwrap();
    let mut section = |id: SectionId| {
        read_section_data(&mut reader, &metadata, id as u32)
            .unwrap()
            .unwrap_or_else(|| panic!("{id:?} section"))
    };
    let names = TextureNamesSection::from_bytes(&section(SectionId::TextureNames))
        .unwrap()
        .names;
    let fluid =
        EnvironmentVolumesSection::from_bytes(&section(SectionId::EnvironmentVolumes)).unwrap();
    let movers =
        KinematicGeometrySection::from_bytes(&section(SectionId::KinematicGeometry)).unwrap();
    let index = |name: &str| {
        let found: Vec<_> = names
            .iter()
            .enumerate()
            .filter(|(_, interned)| *interned == name)
            .map(|(position, _)| position)
            .collect();
        assert_eq!(found.len(), 1, "{name} interned once in {names:?}");
        found[0]
    };
    // The fixture exercises every split case.
    let named = |indices: BTreeSet<u32>| -> BTreeSet<&str> {
        indices
            .into_iter()
            .map(|i| names[i as usize].as_str())
            .collect()
    };
    let fluid_names = named(
        fluid
            .volumes
            .iter()
            .flat_map(|volume| &volume.surface_faces)
            .map(|face| face.texture_index)
            .collect(),
    );
    assert_eq!(
        fluid_names,
        BTreeSet::from(["bounce/water", "bounce/white"])
    );
    let mover_names = named(
        movers
            .movers
            .iter()
            .flat_map(|mover| &mover.face_meta)
            .map(|face| face.texture_index)
            .collect(),
    );
    assert_eq!(mover_names, BTreeSet::from(["bounce/lift"]));
    // Fluid-only names append after every world and mover name.
    assert_eq!(index("bounce/water"), names.len() - 1);
    assert!(index("bounce/white") < index("bounce/lift"));

    // Every interned name passes through the bake loop exactly once. The
    // material stage derives stats for each of its names; the tail does not.
    assert_eq!(observed.texture_count, names.len());
    assert_eq!(
        observed.texture_count - observed.stats_calls,
        1,
        "the fluid tail bakes only the fluid-only name"
    );
    assert_eq!(observed.decode_attempts.len(), 4, "{observed:?}");
    assert!(observed.decode_attempts.values().all(|&count| count == 1));
    for stem in ["red", "white", "water", "lift"] {
        assert!(
            observed
                .decode_attempts
                .keys()
                .any(|path| path.ends_with(format!("bounce/{stem}.png"))),
            "{stem} decoded"
        );
    }

    let report: Vec<String> = logs
        .records()
        .into_iter()
        .filter_map(|record| {
            record
                .message
                .strip_prefix("[prl-build] ")
                .map(str::to_owned)
        })
        .collect();
    let totals: Vec<_> = report
        .iter()
        .filter(|line| line.starts_with("texture bytes:"))
        .collect();
    assert_eq!(totals.len(), 1, "one byte report: {report:?}");
    assert!(
        totals[0].ends_with("across 4 material bundle(s)"),
        "{}",
        totals[0]
    );
    let charged: Vec<_> = report
        .iter()
        .filter_map(|line| line.strip_prefix("  largest: "))
        .map(|line| line.split_whitespace().next().unwrap())
        .collect();
    let mut sorted = charged.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        ["bounce/lift", "bounce/red", "bounce/water", "bounce/white"],
        "each bundle charged once, under its world, mover or fluid name"
    );
}

// Pin P46: a map name resolves only under its own `collection/stem`. Every
// spelling of `signs/bar` reaches its bundle and reads `["signs/bar"]`; the bare
// `bar` and a stale collection, `oldcoll/bar`, resolve no file, take no
// sidecar, and pack no glow.
#[test]
fn only_the_qualified_name_resolves_its_bundle_and_materials_toml_strength() {
    let root = tempfile::tempdir().unwrap();
    let textures = root.path().join("textures");
    std::fs::create_dir_all(textures.join("signs")).unwrap();
    for (stem, pixel) in [("bar", [90, 20, 20, 255]), ("bar_e", [255, 128, 0, 255])] {
        image::RgbaImage::from_pixel(2, 2, image::Rgba(pixel))
            .save(textures.join(format!("signs/{stem}.png")))
            .unwrap();
    }
    let prm_root = root.path().join("materials");
    let names = ["signs/bar", "textures/Signs/Bar", "bar", "oldcoll/bar"].map(str::to_owned);
    let toml = MaterialsToml::parse(
        root.path().join("materials.toml"),
        "[\"signs/bar\"]\nemissive = 4\n",
    );
    let logs = LogCapture::start();
    let mut stage = bake_world_materials_at(
        &names,
        &TextureIndex::of_root(&textures),
        &SurfaceClasses::default(),
        &prm_root,
        toml,
        1.0,
    )
    .unwrap();
    let map = root.path().join("maps/bar.map");
    let args = crate::parse_args_from([map.to_string_lossy().into_owned()].into_iter()).unwrap();
    let (emissive, _) = bake_remaining_textures(
        &args,
        &names,
        &[],
        &textures,
        &TextureIndex::of_root(&textures),
        &SurfaceClasses::default(),
        &prm_root,
        &mut stage,
    )
    .unwrap();
    let strengths: Vec<f32> = emissive.iter().map(|texture| texture.strength).collect();
    assert_eq!(strengths, [4.0, 4.0, 0.0, 0.0], "{names:?}");
    assert!(
        emissive[..2]
            .iter()
            .all(|texture| texture.glow_color[0] > 0.9),
        "both spellings of `signs/bar` resolved the `_e` map"
    );
    assert_eq!(emissive[2..], [EmissiveTexture::DARK; 2]);
    let keys: Vec<[u8; 32]> = names.iter().map(|name| stage.name_to_key[name]).collect();
    assert_ne!(keys[0], [0u8; 32]);
    assert_eq!(keys[1], keys[0], "one bundle for both spellings");
    assert_eq!(keys[2], [0u8; 32], "a bare stem resolves nothing");
    assert_eq!(
        keys[3], [0u8; 32],
        "a missing collection does not fall back"
    );
    for record in logs.records() {
        assert!(
            !(record.level <= log::Level::Warn && record.message.contains("materials.toml")),
            "the only entry names a resolved texture: {}",
            record.message
        );
    }
}

/// Compile the shared-name room (world `bounce/red` and `bounce/white`, mover
/// `bounce/lift`, fluid-only `bounce/water`) under `root`; the PRL path.
fn compile_shared_name_room(root: &Path) -> std::path::PathBuf {
    std::fs::create_dir_all(root.join("maps")).unwrap();
    let map = root.join("maps/shared.map");
    std::fs::write(&map, shared_name_room_map()).unwrap();
    let output = root.join("shared.prl");
    let path = |path: &Path| path.to_string_lossy().into_owned();
    let args = crate::parse_args_from(
        [
            path(&map),
            "-o".to_owned(),
            path(&output),
            "--baked-root".to_owned(),
            path(&root.join("baked")),
            "--no-cache".to_owned(),
            "--jobs".to_owned(),
            "1".to_owned(),
            "--lightmap-density".to_owned(),
            "0.25".to_owned(),
        ]
        .into_iter(),
    )
    .unwrap();
    let started = std::time::Instant::now();
    let reporter: std::sync::Arc<dyn crate::reporter::Reporter> = std::sync::Arc::new(
        crate::reporter::PlainReporter::new(started, crate::logger::LogSink::default()),
    );
    crate::pipeline::run(
        &args,
        None,
        started,
        reporter,
        std::sync::Arc::new(crate::governor::Governor::new(1, false)),
    )
    .expect("fixture compiles");
    output
}

// Acceptance A1b/A1c: one `materials.toml` strength reaches world faces, a
// mover and a fluid-only texture, warning nothing; and the bake's capture
// term, the section the loader carries and the runtime material uniform all
// read that one number. Pins P46 (a spelling) and P47 (fluid-only).
#[test]
fn materials_toml_strength_reaches_id_60_capture_and_runtime_uniform_alike() {
    use crate::surface_materials::SurfaceMaterials;
    use postretro_level_format::emissive::EmissiveSection;
    use postretro_level_format::texture_cache_keys::TextureCacheKeysSection;
    use postretro_render_cpu::material_plan::MaterialUniformPlan;
    use postretro_render_cpu::surface_depth::{SurfaceDepthQuality, SurfaceReliefLevels};

    let root = tempfile::tempdir().unwrap();
    write_textures(root.path());
    write_texture(root.path(), "lift", [40, 160, 40]);
    for glow in ["red_e", "lift_e", "water_e"] {
        write_texture(root.path(), glow, [255, 128, 0]);
    }
    std::fs::write(
        root.path().join("materials.toml"),
        "[\"bounce/red\"]\nemissive = 4.0\n\n\
         [\"textures/BOUNCE/lift\"]\nemissive = 4\n\n\
         [\"bounce/water\"]\nemissive = 4.0\n",
    )
    .unwrap();
    let logs = LogCapture::start();
    let output = compile_shared_name_room(root.path());
    for record in logs.records() {
        assert!(
            !(record.level <= log::Level::Warn && record.message.contains("materials.toml")),
            "a valid entry warns nothing: {}",
            record.message
        );
    }

    let mut reader = std::io::Cursor::new(std::fs::read(&output).unwrap());
    let metadata = read_container(&mut reader).unwrap();
    let mut section = |id: SectionId| {
        read_section_data(&mut reader, &metadata, id as u32)
            .unwrap()
            .unwrap_or_else(|| panic!("{id:?} section"))
    };
    let names = TextureNamesSection::from_bytes(&section(SectionId::TextureNames))
        .unwrap()
        .names;
    let keys = TextureCacheKeysSection::from_bytes(&section(SectionId::TextureCacheKeys)).unwrap();
    let emissive = EmissiveSection::from_bytes(&section(SectionId::Emissive)).unwrap();
    assert_eq!(emissive.textures.len(), names.len(), "one record per name");
    assert!(emissive.volumes.is_empty());
    let index = |name: &str| names.iter().position(|n| n == name).unwrap();
    // Independent sRGB decode of the `_e` texel (255, 128, 0).
    let half = ((128.0f64 / 255.0 + 0.055) / 1.055).powf(2.4) as f32;
    let glow = [1.0, half, 0.0];
    for name in ["bounce/red", "bounce/lift", "bounce/water"] {
        let record = emissive.textures[index(name)];
        assert_eq!(record.strength, 4.0, "{name}");
        for (actual, expected) in record.glow_color.iter().zip(glow) {
            assert!(
                (actual - expected).abs() < 1e-6,
                "{name}: {:?}",
                record.glow_color
            );
        }
    }
    assert_eq!(
        emissive.textures[index("bounce/white")],
        postretro_level_format::emissive::EmissiveTexture::DARK,
        "no _e map"
    );

    // The capture's emissive term is the `_e` texel times that strength.
    let red = index("bounce/red");
    let key_map: HashMap<String, [u8; 32]> = names
        .iter()
        .cloned()
        .zip(keys.keys.iter().copied())
        .collect();
    let prm_root = root.path().join("baked/materials");
    let materials = SurfaceMaterials::new(&names, &key_map, &emissive.textures, &prm_root);
    let term = materials.sample(red as u32, [0.5, 0.5], 1.0).emissive;
    for (channel, value) in term.to_array().into_iter().enumerate() {
        assert!(
            (value - glow[channel] * 4.0).abs() < 1e-5,
            "capture term {term}"
        );
    }

    // The runtime reads the same record and packs it into the uniform.
    let world = postretro_level_loader::load_prl(output.to_str().unwrap()).unwrap();
    assert_eq!(world.emissive, emissive);
    let plan = MaterialUniformPlan::new(
        postretro_render_data::material::Material::Default,
        world.emissive.texture_strength(red),
        false,
        1,
        SurfaceReliefLevels::FLAT,
    );
    assert_eq!(
        plan.uniform_bytes(SurfaceDepthQuality::On)[4..8],
        4.0f32.to_le_bytes()
    );
}

// Acceptance A1a/A1b: no `materials.toml` compiles silently at defaults: 1
// with an `_e` map, 0 without.
#[test]
fn a_mod_without_materials_toml_compiles_silently_at_default_strengths() {
    let root = tempfile::tempdir().unwrap();
    write_textures(root.path());
    write_texture(root.path(), "lift", [40, 160, 40]);
    write_texture(root.path(), "red_e", [255, 255, 255]);
    let logs = LogCapture::start();
    let output = compile_shared_name_room(root.path());
    for record in logs.records() {
        assert!(
            !record.message.contains("materials.toml"),
            "an absent file is silent: {}",
            record.message
        );
    }
    let mut reader = std::io::Cursor::new(std::fs::read(&output).unwrap());
    let metadata = read_container(&mut reader).unwrap();
    let mut section = |id: SectionId| {
        read_section_data(&mut reader, &metadata, id as u32)
            .unwrap()
            .unwrap_or_else(|| panic!("{id:?} section"))
    };
    let names = TextureNamesSection::from_bytes(&section(SectionId::TextureNames))
        .unwrap()
        .names;
    let emissive = postretro_level_format::emissive::EmissiveSection::from_bytes(&section(
        SectionId::Emissive,
    ))
    .unwrap();
    let strengths: HashMap<&str, f32> = names
        .iter()
        .map(String::as_str)
        .zip(emissive.textures.iter().map(|texture| texture.strength))
        .collect();
    assert_eq!(strengths["bounce/red"], 1.0);
    for name in ["bounce/white", "bounce/lift", "bounce/water"] {
        assert_eq!(strengths[name], 0.0, "{name} has no _e map");
    }
}
