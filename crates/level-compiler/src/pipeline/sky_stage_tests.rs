// Which faces a level's skies are placed by, and what the build says of them.
// See: context/lib/testing_guide.md

use log::Level;
use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_test_log_capture::LogCapture;
use serde_json::json;

use super::*;
use crate::geometry::FaceIndexRange;
use crate::map_data::MapData;
use crate::map_format::MapFormat;
use crate::materials_toml::MaterialsToml;
use crate::texture_mips::TextureIndex;

/// A texture's name, and the corners of the face that wears it.
type Face<'a> = (usize, &'a [[f32; 3]]);

fn vertex(position: [f32; 3]) -> Vertex {
    Vertex {
        position,
        uv: [0.0; 2],
        normal_oct: [0; 2],
        tangent_packed: [0; 2],
        lightmap_uv: [0; 2],
        lightmap_block: 0,
        animated_block: 0,
    }
}

fn geometry(names: &[&str], faces: &[Face<'_>]) -> GeometryResult {
    let mut section = GeometrySection {
        vertices: Vec::new(),
        indices: Vec::new(),
        faces: Vec::new(),
    };
    let mut ranges = Vec::new();
    for (texture, corners) in faces {
        let base = section.vertices.len() as u32;
        ranges.push(FaceIndexRange {
            index_offset: section.indices.len() as u32,
            index_count: corners.len() as u32,
        });
        section.vertices.extend(corners.iter().copied().map(vertex));
        section
            .indices
            .extend((0..corners.len() as u32).map(|at| base + at));
        section.faces.push(FaceMeta {
            leaf_index: 0,
            texture_index: *texture as u32,
        });
    }
    GeometryResult {
        geometry: section,
        texture_names: TextureNamesSection {
            names: names.iter().map(|name| (*name).to_owned()).collect(),
        },
        face_index_ranges: ranges,
        face_ids: Vec::new(),
        see_through: Vec::new(),
        sky: Default::default(),
    }
}

/// The classes of a map whose one brush wears `names`, under `toml`.
fn classes(names: &[&str], toml: &str) -> SurfaceClasses {
    let planes = [
        "( 0 0 0 ) ( 0 1 0 ) ( 0 0 1 )",
        "( 0 0 0 ) ( 0 0 1 ) ( 64 0 0 )",
        "( 0 0 0 ) ( 64 0 0 ) ( 0 1 0 )",
        "( 64 64 64 ) ( 0 64 64 ) ( 64 65 64 )",
        "( 64 64 64 ) ( 64 64 65 ) ( 0 64 64 )",
        "( 64 64 64 ) ( 64 64 65 ) ( 64 65 64 )",
    ];
    let sides: String = planes
        .iter()
        .zip(names.iter().cycle())
        .map(|(plane, name)| format!("{plane} {name} 0 0 0 1 1\n"))
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sky.map");
    let spawn = "{\n\"classname\" \"player_spawn\"\n\"origin\" \"0 0 0\"\n}\n";
    let text = format!("{{\n\"classname\" \"worldspawn\"\n{{\n{sides}}}\n}}\n{spawn}");
    std::fs::write(&path, text).unwrap();
    let map: MapData = crate::parse::parse_map_file(&path, MapFormat::IdTech2).unwrap();
    SurfaceClasses::of_map(
        &map,
        &TextureIndex::of_root(dir.path()),
        &MaterialsToml::parse("mod/materials.toml".into(), toml),
        None,
    )
}

const TOML: &str = "[\"test/roof\"]\nsky = \"rooftop\"\n[\"test/pit\"]\nsky = \"below\"\n";
const NAMES: [&str; 3] = ["test/brick", "test/roof", "test/pit"];

/// Skies `rooftop`, with a ring 60 m off, and `below`, with no layer.
fn document() -> SkyDocument {
    let sky = |name: &str, layers| {
        json!({
            "name": name,
            "zenith": [0.1, 0.1, 0.1],
            "horizon": [0.2, 0.2, 0.2],
            "wind": 0,
            "moon": { "angles": [0, 0, 0], "color": [0, 0, 0] },
            "cityGlow": { "color": [0, 0, 0], "strength": 1 },
            "layers": layers,
        })
    };
    let ring = json!({
        "from": "ring", "kind": "horizon", "image": "skies/city", "distance": 60
    });
    let skies = json!([sky("rooftop", json!([ring])), sky("below", json!([]))]);
    SkyDocument::from_json(&json!({ "version": 1, "skies": skies }).to_string()).unwrap()
}

/// Every name is one 8 by 8 picture.
struct OnePicture;

impl SkyImageFiles for OnePicture {
    fn read(&self, name: &str) -> std::io::Result<Option<Vec<u8>>> {
        if name.ends_with("_n") || name.ends_with("_e") {
            return Ok(None);
        }
        let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 9, 255]));
        let mut file = std::io::Cursor::new(Vec::new());
        image.write_to(&mut file, image::ImageFormat::Png).unwrap();
        Ok(Some(file.into_inner()))
    }
}

fn bake(geometry: &GeometryResult, document: Option<&SkyDocument>) -> LevelSkies {
    let classes = classes(&NAMES, TOML);
    let worn = drawn_textures(geometry, &classes);
    let codec = BlockCodec::Zstd;
    LevelSkies::bake(
        geometry,
        &classes,
        &worn,
        document,
        &OnePicture,
        codec,
        None,
    )
}

/// Settles `skies` over `names`, all opaque before.
fn settle(skies: &mut LevelSkies, names: &[&str]) -> (Option<SkySection>, SurfaceClassSection) {
    let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    let mut classes = SurfaceClassSection::opaque(names.len());
    let section = skies.settle(&names, &mut classes).cloned();
    (section, classes)
}

const FLOOR: [[f32; 3]; 3] = [[90.0, 0.0, 0.0], [99.0, 0.0, 0.0], [90.0, 0.0, 9.0]];
const NEAR: [[f32; 3]; 3] = [[-4.0, 10.0, 0.0], [4.0, 10.0, 0.0], [4.0, 10.0, 8.0]];
const HIGH: [[f32; 3]; 3] = [[0.0, 14.0, 2.0], [4.0, 14.0, 2.0], [4.0, 14.0, 6.0]];

#[test]
fn a_sky_is_anchored_mid_bounds_of_every_face_that_wears_it() {
    let faces: [Face<'_>; 4] = [(0, &FLOOR), (1, &NEAR), (1, &HIGH), (2, &FLOOR)];
    let logs = LogCapture::start();
    let mut skies = bake(&geometry(&NAMES, &faces), Some(&document()));
    logs.assert_nothing_above(Level::Info);

    // A fluid's texture joins the names after geometry's.
    let names = [
        "test/brick",
        "test/roof",
        "test/pit",
        "test/water",
        "textures/test/ROOF",
    ];
    let (section, classes) = settle(&mut skies, &names);
    let section = section.expect("two skies");
    let of = |name: &str| {
        let at = section.skies.iter().position(|sky| sky.name == name);
        at.expect("the sky is baked")
    };
    assert_eq!(section.skies[of("rooftop")].anchor, [0.0, 12.0, 4.0]);
    assert_eq!(section.skies[of("below")].anchor, [94.5, 0.0, 4.5]);
    let map: Vec<_> = section
        .textures
        .iter()
        .map(|t| (t.texture, usize::from(t.sky)))
        .collect();
    assert_eq!(
        map,
        [(1, of("rooftop")), (2, of("below")), (4, of("rooftop"))]
    );
    let sky_at = |at: u32| classes.texture(at as usize) == TextureSurface::Sky;
    assert_eq!(
        [0, 1, 2, 3, 4].map(sky_at),
        [false, true, true, false, true]
    );
    assert!(section.validate_against_level(&classes).is_ok());

    let lines = skies.lines().join("\n");
    assert!(
        lines.starts_with("Skies: 2 sky(s), 1 image(s) of "),
        "{lines}"
    );
    assert!(lines.contains("  rooftop: 1 layer(s), 0 control(s), images 256 bytes decoded"));
    assert!(lines.contains("tiles 0% empty and 100% solid; 0 layer(s) dropped; 2 face(s)"));
    assert!(lines.contains("  below: 0 layer(s)"), "{lines}");
}

#[test]
fn a_texture_whose_sky_is_missing_or_undrawn_stays_an_opaque_wall() {
    let logs = LogCapture::start();
    let mut skies = bake(&geometry(&NAMES, &[(1, &NEAR)]), None);
    logs.assert_logged_once(
        Level::Warn,
        "[prl-build] mod/materials.toml:2: [\"test/roof\"] sky = \"rooftop\" names no sky the \
         mod lists; the texture draws its own PNG as a wall",
    );
    let (section, classes) = settle(&mut skies, &NAMES);
    assert_eq!(section, None);
    assert_eq!(classes, SurfaceClassSection::opaque(3));
    assert!(skies.lines().is_empty());

    // `test/pit` is on no drawn face, so its sky is not even looked for.
    logs.clear();
    let mut skies = bake(&geometry(&NAMES, &[(1, &NEAR)]), Some(&document()));
    logs.assert_nothing_above(Level::Info);
    let (section, classes) = settle(&mut skies, &NAMES);
    assert_eq!(section.map(|section| section.skies.len()), Some(1));
    assert_eq!(classes.texture(2), TextureSurface::Opaque);
}

#[test]
fn faces_past_a_layers_parallax_warn_with_the_layers_name() {
    let far = [[-40.0, 10.0, 0.0], [40.0, 10.0, 0.0], [40.0, 10.0, 8.0]];
    let logs = LogCapture::start();
    bake(&geometry(&NAMES, &[(1, &far)]), Some(&document()));
    let warned: Vec<_> = logs
        .records()
        .into_iter()
        .filter(|record| record.level == Level::Warn)
        .collect();
    let [warning] = warned.as_slice() else {
        panic!("one warning: {warned:?}");
    };
    for part in ["rooftop", "ring", "distance"] {
        assert!(
            warning.message.contains(part),
            "{part}: {}",
            warning.message
        );
    }
}

/// A light of `light_type` whose shadows go `shadow_type`'s way.
fn light(light_type: LightType, shadow_type: ShadowType) -> MapLight {
    MapLight {
        origin: glam::DVec3::ZERO,
        carrier: String::new(),
        light_type,
        intensity: 1.0,
        color: [1.0; 3],
        falloff_model: crate::map_data::FalloffModel::Linear,
        falloff_range: 10.0,
        light_size: 0.0,
        angular_diameter: 0.0,
        cone_angle_inner: None,
        cone_angle_outer: None,
        cone_direction: Some([0.0, -1.0, 0.0]),
        animation: None,
        bake_only: false,
        is_dynamic: false,
        casts_entity_shadows: false,
        is_animated: false,
        tags: vec![],
        shadow_type,
        area: None,
    }
}

#[test]
fn a_baked_sky_flags_its_faces_and_names_each_sun_it_keeps_out() {
    const STAYS_OUT: &str = "has _shadow_type sdf, so its shadows trace in play";
    let faces: [Face<'_>; 4] = [(0, &FLOOR), (1, &NEAR), (1, &HIGH), (2, &FLOOR)];
    let mut lights = [
        light(LightType::Directional, ShadowType::StaticLightMap),
        light(LightType::Directional, ShadowType::Sdf),
        light(LightType::Point, ShadowType::Sdf),
        light(LightType::Directional, ShadowType::Sdf),
    ];
    // A dynamic light bakes nothing, whatever the sky does.
    lights[3].is_dynamic = true;
    let labels = ["day", "dusk", "lamp", "moving"].map(str::to_owned);

    let mut geometry = geometry(&NAMES, &faces);
    let skies = bake(&geometry, Some(&document()));
    let logs = LogCapture::start();
    skies.flag_faces(&mut geometry, &lights, &labels);
    let shows: Vec<_> = (0..4).map(|face| geometry.shows_sky(face)).collect();
    assert_eq!(shows, [false, true, true, true]);
    let said: Vec<_> = logs
        .records()
        .into_iter()
        .filter(|record| record.message.contains(STAYS_OUT))
        .collect();
    let [warning] = said.as_slice() else {
        panic!("one warning: {said:?}");
    };
    assert_eq!(warning.level, Level::Warn);
    assert!(
        warning.message.contains("dusk has "),
        "{}",
        warning.message
    );

    // With its sky missing a texture is a wall, so no sun is kept out by it.
    logs.clear();
    let mut walls = self::geometry(&NAMES, &faces);
    let none = bake(&walls, None);
    logs.clear();
    none.flag_faces(&mut walls, &lights, &labels);
    assert!(walls.sky.is_empty());
    logs.assert_nothing_above(Level::Info);
}
