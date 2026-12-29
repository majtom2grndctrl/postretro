use super::*;

fn spark(name: &str) -> ParticleEffect {
    ParticleEffect {
        name: name.to_owned(),
        layers: Arc::new([layer()]),
    }
}

fn layer() -> ParticleLayer {
    ParticleLayer {
        burst: [4, 7],
        ..ParticleLayer::new(
            ParticleBlend::Additive,
            "gore/blood_drop",
            DrawRange::fixed(200.0),
        )
    }
}

/// The key path that refuses `layer` as an effect's second layer.
fn refused(edit: impl FnOnce(&mut ParticleLayer)) -> Option<String> {
    let mut edited = layer();
    edit(&mut edited);
    ParticleEffect {
        name: "effect".to_owned(),
        layers: Arc::new([layer(), edited]),
    }
    .validate()
    .err()
    .map(|error| error.field)
}

#[test]
fn a_field_out_of_range_is_named_by_its_key_path() {
    type Edit = fn(&mut ParticleLayer);
    let cases: &[(&str, Edit)] = &[
        ("sprite", |l| l.sprite.clear()),
        ("sprite", |l| l.sprite = "../secret".to_owned()),
        ("sprite", |l| l.sprite = "smoke/smoke_00.PNG".to_owned()),
        ("sprite", |l| l.sprite = "/rooted".to_owned()),
        ("sprite", |l| l.sprite = "gore\\drop".to_owned()),
        ("delayMs", |l| l.delay_ms = DrawRange::fixed(-1.0)),
        ("burst", |l| l.burst = [5, 4]),
        ("rate", |l| l.rate = f32::NAN),
        ("durationMs", |l| l.duration_ms = Some(0.0)),
        ("lifetimeMs", |l| l.lifetime_ms = DrawRange::ZERO),
        ("lifetimeMs", |l| {
            l.lifetime_ms = DrawRange::new(200.0, 100.0)
        }),
        ("spawnArea.radius", |l| {
            l.spawn_area = Some(SpawnArea::Sphere(-1.0))
        }),
        ("spawnArea.box", |l| {
            l.spawn_area = Some(SpawnArea::Box([1.0, f32::INFINITY, 1.0]))
        }),
        ("direction", |l| {
            l.direction = ParticleDirection::Along([0.0; 3])
        }),
        ("spreadDegrees", |l| l.spread_degrees = 181.0),
        ("speed", |l| l.speed = DrawRange::new(3.0, 1.0)),
        ("inheritVelocity", |l| l.inherit_velocity = f32::INFINITY),
        ("gravityScale", |l| {
            l.gravity_scale = DrawRange::fixed(f32::NAN)
        }),
        ("drag", |l| l.drag = DrawRange::fixed(-0.1)),
        ("collide.bounce", |l| {
            l.collide = Some(ParticleCollide::Bounce(1.1))
        }),
        ("size", |l| l.size = Some(DrawRange::ZERO)),
        ("sizeOverLifetime", |l| l.size_over_lifetime = Arc::new([])),
        ("rotationDegrees", |l| {
            l.rotation_degrees = DrawRange::new(360.0, 0.0)
        }),
        ("spinDegreesPerSecond", |l| {
            l.spin_degrees_per_second = DrawRange::fixed(f32::INFINITY)
        }),
        ("stretchMs", |l| l.stretch_ms = -1.0),
        ("frames.fps", |l| l.frames = ParticleFrames::PerSecond(0.0)),
        ("color", |l| l.color[1][2] = -0.1),
        ("colorOverLifetime", |l| {
            l.color_over_lifetime = Arc::new([])
        }),
        ("opacityOverLifetime", |l| {
            l.opacity_over_lifetime = Arc::new([0.0, 1.01])
        }),
        ("emissive", |l| l.emissive = DrawRange::fixed(-1.0)),
        ("emissiveOverLifetime", |l| {
            l.emissive_over_lifetime = Arc::new([f32::NAN])
        }),
        ("scatterBias", |l| l.scatter_bias = 100.5),
    ];
    for (field, edit) in cases {
        assert_eq!(
            refused(edit).as_deref(),
            Some(format!("layers[1].{field}").as_str())
        );
    }
    assert_eq!(refused(|_| {}), None);
}

#[test]
fn a_layer_needs_a_burst_or_a_rate() {
    assert_eq!(
        refused(|layer| layer.burst = [0, 0]).as_deref(),
        Some("layers[1]")
    );
    assert_eq!(
        refused(|layer| {
            layer.burst = [0, 0];
            layer.rate = 0.5;
        }),
        None
    );
}

#[test]
fn an_effect_needs_a_layer() {
    let empty = ParticleEffect {
        name: "empty".to_owned(),
        layers: Arc::new([]),
    };
    assert_eq!(empty.validate().unwrap_err().field, "layers");
}

#[test]
fn a_bad_entry_drops_alone() {
    let mut broken = spark("broken");
    broken.layers = Arc::new([ParticleLayer {
        burst: [9, 1],
        ..layer()
    }]);
    let shapeless = DescriptorError::InvalidShape {
        reason: "`particles[1].layers` is required".to_owned(),
    };
    let mut second = spark("sparks");
    second.layers = Arc::new([layer(), layer()]);
    let registry = ParticleEffectRegistry::from_declarations(
        "test",
        [
            Ok(spark("sparks")),
            Err(shapeless),
            Ok(broken),
            Ok(second),
            Ok(spark("")),
            Ok(spark("  ")),
            Ok(spark("dust ")),
            Ok(spark(&"n".repeat(MAX_PARTICLE_NAME_BYTES + 1))),
            Ok(spark("smoke")),
        ],
    );
    let own: Vec<_> = registry
        .iter()
        .map(|effect| effect.name.as_str())
        .filter(|name| !name.starts_with(ENGINE_NAME_PREFIX))
        .collect();
    assert_eq!(own, ["sparks", "smoke"]);
    assert_eq!(registry.get("sparks").unwrap().layers.len(), 1);
}

#[test]
fn the_engines_prefix_is_its_own_and_a_mods_blood_leaves_the_engines() {
    let registry = ParticleEffectRegistry::from_declarations(
        "test",
        [Ok(spark(ENGINE_BLOOD)), Ok(spark("blood"))],
    );
    assert_eq!(registry.get("blood"), Some(&spark("blood")));
    let engines = registry.get(ENGINE_BLOOD).unwrap();
    assert_ne!(engines.layers, spark("blood").layers);
    assert_eq!(
        ParticleEffectRegistry::default().get(ENGINE_BLOOD),
        Some(engines)
    );
}

#[test]
fn the_engines_effects_pass_their_own_checks() {
    for effect in engine_particles() {
        assert_eq!(effect.validate(), Ok(()), "{}", effect.name);
        assert!(effect.name.starts_with(ENGINE_NAME_PREFIX));
    }
}

#[test]
fn a_missing_name_is_reported_once_and_the_record_stays_bounded() {
    let registry = ParticleEffectRegistry::default();
    assert!(registry.first_miss("ghost"));
    assert!(!registry.first_miss("ghost"));
    assert!(registry.first_miss("other"));
    for count in 0..2 * MAX_WARNED_NAMES {
        registry.first_miss(&count.to_string());
    }
    assert_eq!(registry.warned.borrow().len(), MAX_WARNED_NAMES);
}
