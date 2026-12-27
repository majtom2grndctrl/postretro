use super::*;

const PASS_STOP: SeeThroughRules = SeeThroughRules {
    shots: SurfaceRule::Pass,
    sight: SurfaceRule::Stop,
};

fn section() -> SurfaceClassSection {
    SurfaceClassSection {
        textures: vec![
            TextureSurface::Opaque,
            TextureSurface::with_default_rules(SurfaceClass::Cutout),
            TextureSurface::with_default_rules(SurfaceClass::Translucent),
            TextureSurface::Cutout(PASS_STOP),
            TextureSurface::Sky,
        ],
    }
}

/// A one-texture section holding `class` and `rules` as raw bytes.
fn one_texture(class: u8, rules: u8) -> Vec<u8> {
    let mut bytes = SurfaceClassSection::opaque(1).to_bytes();
    let record = bytes.len() - 2;
    bytes[record..].copy_from_slice(&[class, rules]);
    bytes
}

fn refusal(bytes: &[u8]) -> String {
    SurfaceClassSection::from_bytes(bytes)
        .expect_err("the loader must refuse this section")
        .to_string()
}

#[test]
fn surface_class_section_round_trips_classes_and_rules() {
    for original in [
        section(),
        SurfaceClassSection::opaque(2),
        SurfaceClassSection::default(),
    ] {
        let bytes = original.to_bytes();
        assert_eq!(bytes.len(), original.byte_len());
        assert_eq!(SurfaceClassSection::from_bytes(&bytes).unwrap(), original);
    }
}

#[test]
fn surface_class_section_lays_out_the_wire_format_little_endian() {
    assert_eq!(
        section().to_bytes(),
        [
            2, 0, // version
            5, 0, 0, 0, // texture count
            0, 0, // opaque
            1, 0b11, // cutout passes both
            2, 0b10, // translucent passes sight alone
            1, 0b01, // cutout, sight stopped
            3, 0, // sky
        ]
    );
}

#[test]
fn default_rules_follow_the_class() {
    use SurfaceRule::{Pass, Stop};
    let rules = |class| {
        let surface = TextureSurface::with_default_rules(class);
        assert_eq!(surface.class(), class);
        (surface.shots(), surface.sight(), surface.is_see_through())
    };
    assert_eq!(rules(SurfaceClass::Opaque), (Stop, Stop, false));
    assert_eq!(rules(SurfaceClass::Cutout), (Pass, Pass, true));
    assert_eq!(rules(SurfaceClass::Translucent), (Stop, Pass, true));
    assert_eq!(rules(SurfaceClass::Sky), (Stop, Stop, false), "a wall");
}

#[test]
fn surface_class_section_refuses_another_version() {
    for version in [0u16, 1, 3, u16::MAX] {
        let mut bytes = section().to_bytes();
        bytes[0..2].copy_from_slice(&version.to_le_bytes());
        let error = refusal(&bytes);
        assert!(error.contains("version"), "{error}");
    }
}

#[test]
fn surface_class_section_refuses_malformed_entries_by_name() {
    for (class, rules, expected) in [
        (4, 0, "class 4"),
        (u8::MAX, 0b11, "class 255"),
        (0, 0b01, "class 0 stops everything but holds rule bits"),
        (0, 0b10, "class 0 stops everything but holds rule bits"),
        (3, 0b10, "class 3 stops everything but holds rule bits"),
        (1, 0b100, "unused bit"),
        (2, 0b1000_0010, "unused bit"),
    ] {
        let error = refusal(&one_texture(class, rules));
        assert!(
            error.contains(expected),
            "class {class} rules {rules}: {error}"
        );
        assert!(error.contains("texture 0"), "{error}");
    }
}

#[test]
fn surface_class_section_refuses_truncated_trailing_and_oversized_counts() {
    let bytes = section().to_bytes();
    for cut in 0..bytes.len() {
        assert!(
            SurfaceClassSection::from_bytes(&bytes[..cut]).is_err(),
            "cut at {cut}"
        );
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(refusal(&trailing).contains("trailing"));
    let mut huge = bytes;
    huge[2..6].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(refusal(&huge).contains("texture count"));
}

#[test]
fn surface_class_section_must_match_the_level_texture_count() {
    assert!(section().validate_against_level(5).is_ok());
    for names in [4, 6] {
        let error = section()
            .validate_against_level(names)
            .unwrap_err()
            .to_string();
        assert!(error.contains("texture names"), "{error}");
    }
}

#[test]
fn texture_reads_opaque_past_the_table() {
    assert_eq!(section().texture(1).class(), SurfaceClass::Cutout);
    assert_eq!(section().texture(99), TextureSurface::Opaque);
}

#[test]
fn sky_textures_are_the_class_three_entries_in_order() {
    let mut section = section();
    section.textures.insert(1, TextureSurface::Sky);
    assert!(section.sky_textures().eq([1, 5]));
}
