use postretro_foundation::{ENGINE_BLOOD, ENGINE_DUST, ImpactDefaults, SurfaceRegistry};

use super::super::test_content::{block, body, content, surface, weapon};
use super::*;

const FIRE: Option<&str> = Some("fire");
const ICE: Option<&str> = Some("ice");

fn grunt() -> ImpactTarget {
    ImpactTarget::Body("grunt".into())
}

/// What a contact on `target`, or on `texture` when it is the world, throws.
fn picked<'a>(
    data: &'a DataRegistry,
    target: &ImpactTarget,
    texture: &str,
    weapon: Option<&str>,
    damage_type: Option<&str>,
) -> (Option<&'a str>, Option<&'a str>) {
    let shot = ImpactShot {
        weapon: weapon.map(Into::into),
        damage_type: damage_type.map(Into::into),
    };
    let picked = pick_effects(data, target, data.surfaces.claim(texture), &shot);
    (picked.target, picked.weapon)
}

/// The target's own effect, with no weapon to change it.
fn own<'a>(
    data: &'a DataRegistry,
    target: &ImpactTarget,
    texture: &str,
    damage_type: Option<&str>,
) -> Option<&'a str> {
    picked(data, target, texture, None, damage_type).0
}

#[test]
fn a_target_that_names_nothing_takes_the_mods_default_and_then_the_engines() {
    let mut data = content(
        vec![surface("moss", block(Some("spores"), &[]))],
        vec![
            body("grunt", Some(block(Some("oil"), &[]))),
            body("ghoul", None),
        ],
        &[],
    );
    let ghoul = ImpactTarget::Body("ghoul".into());
    let undeclared = ImpactTarget::Body("someone_elses".into());
    let unnamed = [&ghoul, &undeclared, &ImpactTarget::UnknownBody];

    assert_eq!(
        own(&data, &ImpactTarget::World, "moss", None),
        Some("spores")
    );
    assert_eq!(own(&data, &grunt(), "", None), Some("oil"));
    assert_eq!(
        own(&data, &ImpactTarget::World, "tile", None),
        Some(ENGINE_DUST)
    );
    for body in unnamed {
        assert_eq!(own(&data, body, "", None), Some(ENGINE_BLOOD), "{body:?}");
    }

    // A mod that sets one default leaves the other the engine's.
    data.replace_impact_defaults(ImpactDefaults {
        surface: Some(block(Some("grit"), &[])),
        body: None,
    });
    assert_eq!(own(&data, &ImpactTarget::World, "tile", None), Some("grit"));
    assert_eq!(
        own(&data, &ImpactTarget::World, "moss", None),
        Some("spores")
    );
    for body in unnamed {
        assert_eq!(own(&data, body, "", None), Some(ENGINE_BLOOD), "{body:?}");
    }

    // A place in surfaces that are gone, before the level's are worked out anew.
    let stale = SurfaceRegistry::new(vec![surface("moss", block(None, &[])); 9]);
    let gone = stale.claim("dirt");
    assert!(gone.is_some());
    let picked = pick_effects(&data, &ImpactTarget::World, gone, &ImpactShot::default());
    assert_eq!(picked.target, Some("grit"));
}

#[test]
fn a_damage_types_row_answers_for_its_type_alone_on_every_target() {
    let rows = |any, fire| block(Some(any), &[("fire", fire)]);
    let mut data = content(
        vec![surface("moss", rows("spores", Some("steam")))],
        vec![
            body("grunt", Some(rows("oil", Some("flames")))),
            body("ghoul", None),
        ],
        &[],
    );
    data.replace_impact_defaults(ImpactDefaults {
        surface: Some(block(
            Some("grit"),
            &[("fire", Some("scorch")), ("ice", None)],
        )),
        body: Some(rows("gore", Some("cinders"))),
    });
    let ghoul = ImpactTarget::Body("ghoul".into());
    for (target, texture, any, fire, ice) in [
        // A type its own block has no row for takes its any-hit effect, never
        // the row the mod's default has for that type.
        (
            &ImpactTarget::World,
            "moss",
            "spores",
            "steam",
            Some("spores"),
        ),
        (&ImpactTarget::World, "tile", "grit", "scorch", None),
        (&grunt(), "", "oil", "flames", Some("oil")),
        (&ghoul, "", "gore", "cinders", Some("gore")),
    ] {
        assert_eq!(own(&data, target, texture, None), Some(any), "{target:?}");
        assert_eq!(own(&data, target, texture, FIRE), Some(fire), "{target:?}");
        assert_eq!(own(&data, target, texture, ICE), ice, "{target:?}");
    }
}

#[test]
fn a_weapon_adds_to_whatever_the_target_throws_or_stands_in_its_place() {
    let data = content(
        vec![surface("moss", block(Some("spores"), &[("fire", None)]))],
        vec![
            body("grunt", Some(block(None, &[("fire", Some("flames"))]))),
            weapon("plain", None),
            weapon("adds", Some(WeaponImpactThrow::Add("arc".into()))),
            weapon("replaces", Some(WeaponImpactThrow::Replace("arc".into()))),
        ],
        &[],
    );
    let grunt = grunt();
    let world = ImpactTarget::World;
    for (target, damage_type, its_own) in [
        (&world, None, Some("spores")),
        (&world, FIRE, None),
        (&grunt, None, None),
        (&grunt, FIRE, Some("flames")),
    ] {
        let with = |weapon| picked(&data, target, "moss", weapon, damage_type);
        for plain in [None, Some("plain"), Some("undeclared")] {
            assert_eq!(with(plain), (its_own, None), "{target:?} {damage_type:?}");
        }
        assert_eq!(with(Some("adds")), (its_own, Some("arc")), "{target:?}");
        assert_eq!(with(Some("replaces")), (None, Some("arc")), "{target:?}");
    }
}
