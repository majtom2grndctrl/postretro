// Pre-bake configuration screen tests: validation, writeback to `Args`, build mode and fidelity, and the drawn form.
// See: context/lib/build_pipeline.md §Build Cache (Bake fidelity)

use super::draw::{field_line, fidelity_value, guidance_line, readonly_line, section_heading};
use super::*;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn default_args() -> Args {
    crate::args::parse_args_from(["input.map"].into_iter().map(str::to_owned)).unwrap()
}

fn buffer_text(terminal: &Terminal<TestBackend>) -> String {
    terminal
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

#[test]
fn validation_matches_cli_metric_and_sample_boundaries() {
    for field in [
        ConfigField::ProbeSpacing,
        ConfigField::LightmapDensity,
        ConfigField::ShDensityFidelity,
    ] {
        match validate_field(field, "0.25") {
            Ok(ValidatedField::Metric(value)) => {
                assert!((value - 0.25).abs() < f32::EPSILON);
            }
            other => panic!("expected accepted metric, got {other:?}"),
        }
        assert!(validate_field(field, "0").is_err());
        assert!(validate_field(field, "inf").is_err());
    }

    let floor = lightmap_bake::SOFT_PROBE_SAMPLES;
    assert_eq!(
        validate_field(ConfigField::SoftShadowSamples, &floor.to_string()),
        Ok(ValidatedField::Samples(floor))
    );
    assert!(validate_field(ConfigField::SoftShadowSamples, &(floor - 1).to_string()).is_err());
    assert!(validate_field(ConfigField::SoftShadowSamples, "1.5").is_err());

    for scale in [1, 2, lightmap_bake::MIN_ATLAS_DIMENSION] {
        assert_eq!(
            validate_field(ConfigField::DirectionTexelScale, &scale.to_string()),
            Ok(ValidatedField::DirectionTexelScale(scale))
        );
    }
    for invalid in ["0", "3", "65", "1.5"] {
        assert!(validate_field(ConfigField::DirectionTexelScale, invalid).is_err());
    }
}

#[test]
fn untouched_density_keeps_map_precedence_and_displays_its_source() {
    let mut args = default_args();
    let form = FormState::from_args(&args, Some(0.025), None);

    assert_eq!(form.lightmap_density, "0.025");
    assert_eq!(form.density_source_label(), "map KVP");
    assert!(!form.lightmap_density_touched);
    apply_outcome(&mut args, &form).unwrap();
    assert_eq!(args.lightmap_density, None);
}

#[test]
fn touched_density_becomes_the_cli_screen_override() {
    let mut args = default_args();
    let mut form = FormState::from_args(&args, Some(0.025), None);
    form.lightmap_density = "0.02".to_owned();
    form.lightmap_density_touched = true;

    apply_outcome(&mut args, &form).unwrap();
    assert!(
        matches!(args.lightmap_density, Some(value) if (value - 0.02).abs() < f32::EPSILON)
    );
}

#[test]
fn sh_density_fidelity_keeps_map_precedence_until_edited() {
    let mut args = default_args();
    let mut form = FormState::from_args(&args, None, Some(0.5));
    assert_eq!(form.sh_density_fidelity, "0.5");
    assert_eq!(form.sh_density_fidelity_source_label(), "map KVP");
    apply_outcome(&mut args, &form).unwrap();
    assert_eq!(args.sh_density_fidelity, None);

    form.sh_density_fidelity = "2".to_owned();
    form.sh_density_fidelity_touched = true;
    apply_outcome(&mut args, &form).unwrap();
    assert_eq!(args.sh_density_fidelity, Some(2.0));
}

#[test]
fn build_mode_writeback_selects_exact_or_warm_cache_contract() {
    let mut args = default_args();
    let mut form = FormState::from_args(&args, None, None);

    assert_eq!(BuildMode::IncrementalBuild.label(), "Incremental build");

    form.build_mode = BuildMode::Production;
    apply_outcome(&mut args, &form).unwrap();
    assert!(args.release);
    assert!(!args.no_cache);

    form.build_mode = BuildMode::IncrementalBuild;
    apply_outcome(&mut args, &form).unwrap();
    assert!(!args.release);
    assert!(!args.no_cache);
}

fn args_from(flags: &[&str]) -> Args {
    crate::args::parse_args_from(
        std::iter::once("input.map")
            .chain(flags.iter().copied())
            .map(str::to_owned),
    )
    .unwrap()
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

// A `--no-cache` launch confirmed unchanged stays an
// incremental build at the fidelity it names (low when none), with its
// cache bypass kept, and never becomes a release bake.
#[test]
fn a_no_cache_launch_confirmed_unchanged_bakes_its_fidelity_and_never_releases() {
    use crate::bake_fidelity::BakeMode;
    for (flags, fidelity) in [
        (&["--no-cache"][..], BakeFidelity::Low),
        (
            &["--no-cache", "--bake-fidelity", "low"][..],
            BakeFidelity::Low,
        ),
        (
            &["--no-cache", "--bake-fidelity", "high"][..],
            BakeFidelity::High,
        ),
    ] {
        let mut args = args_from(flags);
        let form = FormState::from_args(&args, None, None);
        assert_eq!(form.build_mode, BuildMode::IncrementalBuild, "{flags:?}");
        assert_eq!(form.fidelity, fidelity, "{flags:?}");

        apply_outcome(&mut args, &form).unwrap();
        assert!(!args.release, "{flags:?}");
        assert!(args.no_cache, "{flags:?} keeps its cache bypass");
        assert_eq!(
            args.bake_mode(),
            BakeMode::Interactive(fidelity),
            "{flags:?}"
        );
    }
}

// The build mode carries fidelity. An incremental build writes
// the field's fidelity back; Production names none and bakes high, so
// no build fails on a flag pair the author did not type.
#[test]
fn the_build_mode_carries_fidelity_and_production_names_none() {
    use crate::bake_fidelity::BakeMode;
    let mut args = default_args();
    let mut form = FormState::from_args(&args, None, None);
    assert_eq!(form.fidelity, BakeFidelity::Low);
    assert_eq!(fidelity_value(&form), "low");

    form.selected = ConfigField::BakeFidelity;
    assert_eq!(handle_key(&mut form, key(KeyCode::Right)), None);
    assert_eq!(form.fidelity, BakeFidelity::High);
    apply_outcome(&mut args, &form).unwrap();
    assert_eq!(args.bake_mode(), BakeMode::Interactive(BakeFidelity::High));
    assert_eq!(args.bake_fidelity, Some(BakeFidelity::High));

    form.build_mode = BuildMode::Production;
    assert_eq!(fidelity_value(&form), "high (Production)");
    handle_key(&mut form, key(KeyCode::Right));
    assert_eq!(
        form.fidelity,
        BakeFidelity::High,
        "Production holds the field"
    );
    apply_outcome(&mut args, &form).unwrap();
    assert!(args.release);
    assert_eq!(args.bake_fidelity, None, "Production names no fidelity");
    assert_eq!(args.bake_mode(), BakeMode::Release);

    let mut released = args_from(&["--release"]);
    let form = FormState::from_args(&released, None, None);
    assert_eq!(form.build_mode, BuildMode::Production);
    apply_outcome(&mut released, &form).unwrap();
    assert_eq!(released.bake_mode(), BakeMode::Release);
}

#[test]
fn direction_texel_scale_defaults_and_writes_back_to_build_args() {
    let mut args = default_args();
    let mut form = FormState::from_args(&args, None, None);

    assert_eq!(
        form.direction_texel_scale,
        lightmap_bake::DIRECTION_TEXEL_SCALE.to_string()
    );
    form.direction_texel_scale = "4".to_owned();
    apply_outcome(&mut args, &form).unwrap();

    assert_eq!(args.direction_texel_scale, 4);
}

#[test]
fn draw_config_renders_effective_density_direction_scale_and_survives_resize() {
    let form = FormState::from_args(&default_args(), Some(0.025), None);
    for (width, height) in [(100, 32), (52, 12)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw_config(frame, &form)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("Pre-bake configuration"));
        if height >= 32 {
            assert!(text.contains("map KVP"));
            assert!(text.contains("Direction texel scale"));
        }
    }
}

#[test]
fn configuration_sections_indent_their_children() {
    let form = FormState::from_args(&default_args(), None, None);

    assert_eq!(section_heading("Files").spans[0].content, "  Files");
    assert_eq!(readonly_line("Input", "map").spans[0].content, "    ");
    assert_eq!(
        field_line(&form, ConfigField::ProbeSpacing, "SH probe spacing", "1").spans[0].content,
        "    "
    );
    assert_eq!(
        field_line(&form, ConfigField::ProbeSpacing, "SH probe spacing", "1").spans[1].content,
        "SH probe spacing          "
    );
    assert_eq!(
        field_line(&form, ConfigField::ProbeSpacing, "SH probe spacing", "1").spans[2].content,
        "> "
    );
    assert_eq!(
        guidance_line("hint".to_owned()).spans[0].content,
        "        hint"
    );
}

#[test]
fn configuration_only_shows_guidance_for_the_selected_field() {
    let mut form = FormState::from_args(&default_args(), None, None);
    form.selected = ConfigField::LightmapDensity;

    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
    terminal.draw(|frame| draw_config(frame, &form)).unwrap();
    let text = buffer_text(&terminal);

    assert!(text.contains("Default 0.025 m/texel; smaller = finer / slower."));
    assert!(!text.contains("Default 1 m; smaller = denser SH / slower."));
    assert!(!text.contains("softer penumbra"));
    assert!(!text.contains("Warm cache: reuses"));
    assert!(!text.contains("SDF voxel size"));
}

#[test]
fn configuration_keeps_cli_voxel_size_unchanged() {
    let mut args = crate::args::parse_args_from(
        ["input.map", "--sdf-voxel-size", "0.25"]
            .into_iter()
            .map(str::to_owned),
    )
    .unwrap();
    let form = FormState::from_args(&args, None, None);

    apply_outcome(&mut args, &form).unwrap();

    assert!((args.voxel_size - 0.25).abs() < f32::EPSILON);
}

#[test]
fn the_reflection_probe_tile_row_cycles_and_writes_back_in_either_build_mode() {
    let mut args = args_from(&["--reflection-probe-tile", "256"]);
    let mut form = FormState::from_args(&args, None, None);
    assert_eq!(form.probe_tile.dimension(), 256, "the row starts at the flag");
    form.selected = ConfigField::ReflectionProbeTile;
    handle_key(&mut form, key(KeyCode::Right));
    assert_eq!(form.probe_tile.dimension(), 512);
    handle_key(&mut form, key(KeyCode::Right));
    assert_eq!(form.probe_tile.dimension(), 128, "the menu wraps");
    handle_key(&mut form, key(KeyCode::Left));
    assert_eq!(form.probe_tile.dimension(), 512);
    apply_outcome(&mut args, &form).unwrap();
    assert_eq!(args.reflection_probe_tile.dimension(), 512);

    // Production honours the tile too: a ship bake keeps the size shown.
    form.build_mode = BuildMode::Production;
    handle_key(&mut form, key(KeyCode::Char(' ')));
    assert_eq!(form.probe_tile.dimension(), 128);
    apply_outcome(&mut args, &form).unwrap();
    assert!(args.release);
    assert_eq!(args.reflection_probe_tile.dimension(), 128);
}

/// The reach the form writes back.
fn written_reach(form: &FormState) -> Option<f32> {
    let mut args = default_args();
    apply_outcome(&mut args, form).unwrap();
    args.reflection_probe_reach
}

// PR23: the reach row starts at the flag and writes it back at fidelity
// `low` only. A switch to `high` or Production names no reach and leaves
// the row inert, keeping its value, so switching back to `low` emits the
// value the row shows. Empty is the default.
#[test]
fn the_reflection_probe_reach_row_applies_only_at_low_and_survives_toggles() {
    let args = args_from(&["--reflection-probe-reach", "40"]);
    let mut form = FormState::from_args(&args, None, None);
    assert_eq!(form.probe_reach, "40", "the row starts at the flag");
    assert_eq!(written_reach(&form), Some(40.0));

    form.selected = ConfigField::BakeFidelity;
    handle_key(&mut form, key(KeyCode::Right));
    assert_eq!(form.fidelity, BakeFidelity::High);
    assert_eq!(written_reach(&form), None, "high names no reach");
    assert_eq!(draw::reach_value(&form), "full (high fidelity)");
    form.selected = ConfigField::ReflectionProbeReach;
    handle_key(&mut form, key(KeyCode::Char('9')));
    handle_key(&mut form, key(KeyCode::Backspace));
    assert_eq!(form.probe_reach, "40", "the row is inert at high");
    form.selected = ConfigField::BakeFidelity;
    handle_key(&mut form, key(KeyCode::Right));
    assert_eq!(
        written_reach(&form),
        Some(40.0),
        "back at low, the row's value"
    );

    form.build_mode = BuildMode::Production;
    assert_eq!(written_reach(&form), None, "Production names no reach");
    form.build_mode = BuildMode::IncrementalBuild;
    assert_eq!(written_reach(&form), Some(40.0));
    assert_eq!(draw::reach_value(&form), "40 m");

    form.selected = ConfigField::ReflectionProbeReach;
    handle_key(&mut form, key(KeyCode::Char('1')));
    handle_key(&mut form, key(KeyCode::Char('2')));
    assert_eq!(
        written_reach(&form),
        Some(12.0),
        "typing replaces the value"
    );
    handle_key(&mut form, key(KeyCode::Backspace));
    handle_key(&mut form, key(KeyCode::Backspace));
    assert_eq!(written_reach(&form), None, "empty is the default");
    assert_eq!(draw::reach_value(&form), "twice each box corner");
}

#[test]
fn the_reflection_probe_reach_row_validates_only_where_it_applies() {
    assert_eq!(
        validate_field(ConfigField::ReflectionProbeReach, "0"),
        Ok(ValidatedField::Reach(Some(0.0)))
    );
    assert_eq!(
        validate_field(ConfigField::ReflectionProbeReach, ""),
        Ok(ValidatedField::Reach(None))
    );
    assert!(validate_field(ConfigField::ReflectionProbeReach, ".").is_err());
    let mut form = FormState::from_args(&default_args(), None, None);
    form.probe_reach = ".".to_owned();
    assert!(!form.validate_all(), "an invalid reach blocks a low build");
    assert_eq!(form.selected, ConfigField::ReflectionProbeReach);
    form.fidelity = BakeFidelity::High;
    assert!(form.validate_all(), "inert at high, it blocks nothing");
    assert_eq!(written_reach(&form), None);
}
