// prl-build's reflection-probe flags: the tile size's menu, the capture reach's metres, their refusals, and a dist recipe's command line.
// See: context/lib/build_pipeline.md §Build Cache (CLI flags)

use crate::args::parse_args_from;

fn parse(flags: &[&str]) -> anyhow::Result<crate::args::Args> {
    parse_args_from(
        std::iter::once("input.map")
            .chain(flags.iter().copied())
            .map(str::to_owned),
    )
}

#[test]
fn the_tile_defaults_to_128() {
    assert_eq!(parse(&[]).unwrap().reflection_probe_tile.dimension(), 128);
}

#[test]
fn the_tile_flag_accepts_each_listed_value() {
    for edge in ["128", "256", "512"] {
        let args = parse(&["--reflection-probe-tile", edge]).unwrap();
        assert_eq!(
            args.reflection_probe_tile.dimension().to_string(),
            edge,
            "{edge}"
        );
    }
}

#[test]
fn the_tile_flag_refuses_every_other_value() {
    for value in ["64", "1024", "100", "-128", "0", "abc", "", "128.0", "nan"] {
        let error = parse(&["--reflection-probe-tile", value])
            .err()
            .unwrap_or_else(|| panic!("`{value}` parsed"))
            .to_string();
        assert!(
            error.contains("--reflection-probe-tile must be one of 128, 256, 512"),
            "`{value}`: {error}"
        );
    }
    assert!(parse(&["--reflection-probe-tile"]).is_err(), "a missing value");
}

// `postretro dist` bakes each recipe as `<source> --release --no-tui
// --baked-root <r> --cache-dir <c> <recipe args> -o <out>`
// (`crates/tool/src/dist/stages.rs`): a recipe naming the tile ships at it.
#[test]
fn a_release_bake_from_a_recipe_honours_the_tile() {
    let args = parse(&[
        "--release",
        "--no-tui",
        "--baked-root",
        "baked",
        "--cache-dir",
        "cache",
        "--reflection-probe-tile",
        "512",
        "-o",
        "out.prl",
    ])
    .unwrap();
    assert!(args.release);
    assert_eq!(args.reflection_probe_tile.dimension(), 512);
}

#[test]
fn the_probe_cache_budget_defaults_to_8_gib_and_takes_the_size_syntax() {
    assert_eq!(
        parse(&[]).unwrap().reflection_probe_cache_max_bytes,
        8 * 1024 * 1024 * 1024
    );
    let args = parse(&["--reflection-probe-cache-max-size", "512MiB"]).unwrap();
    assert_eq!(args.reflection_probe_cache_max_bytes, 512 * 1024 * 1024);
    assert!(parse(&["--reflection-probe-cache-max-size", "lots"]).is_err());
}

#[test]
fn the_reach_flag_takes_metres_and_defaults_to_absent() {
    assert_eq!(parse(&[]).unwrap().reflection_probe_reach, None);
    for (value, metres) in [("40", 40.0), ("12.5", 12.5), ("0", 0.0)] {
        let args = parse(&["--reflection-probe-reach", value]).unwrap();
        assert_eq!(args.reflection_probe_reach, Some(metres), "{value}");
    }
    let low = parse(&["--bake-fidelity", "low", "--reflection-probe-reach", "40"]).unwrap();
    assert_eq!(low.reflection_probe_reach, Some(40.0));
}

#[test]
fn the_reach_flag_refuses_negative_nan_infinite_and_non_numeric_values() {
    for value in [
        "-1", "-0.5", "NaN", "nan", "inf", "-inf", "infinity", "forty", "", "1e40",
    ] {
        let error = parse(&["--reflection-probe-reach", value])
            .map(|args| args.reflection_probe_reach)
            .expect_err(value)
            .to_string();
        assert!(
            error.contains("--reflection-probe-reach must be a distance in metres"),
            "{value}: {error}"
        );
    }
    assert!(
        parse(&["--reflection-probe-reach"]).is_err(),
        "a missing value"
    );
}

// Reach is a `low` approximation: `--release` and `--bake-fidelity high`
// always capture full reach, so naming it beside either is a usage error
// that names both flags.
#[test]
fn the_reach_flag_beside_release_or_high_fidelity_is_a_usage_error() {
    for flags in [
        &["--release", "--reflection-probe-reach", "40"][..],
        &["--reflection-probe-reach", "40", "--release"][..],
        &["--bake-fidelity", "high", "--reflection-probe-reach", "40"][..],
        &["--reflection-probe-reach", "0", "--bake-fidelity", "high"][..],
    ] {
        let error = parse(flags)
            .map(|_| ())
            .expect_err("a usage error")
            .to_string();
        assert!(
            error.contains("--reflection-probe-reach") && error.contains("full reach"),
            "{flags:?}: {error}"
        );
        let other = if flags.contains(&"--release") {
            "--release"
        } else {
            "--bake-fidelity high"
        };
        assert!(error.contains(other), "{flags:?}: {error}");
    }
}
