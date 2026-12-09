// prl-build's reflection-probe flags: the tile size's menu, its refusals, the cache budget, a dist recipe's command line, and the retired reach flag refused as unknown.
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
    assert!(
        parse(&["--reflection-probe-tile"]).is_err(),
        "a missing value"
    );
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

// Capture reach is retired: a recipe or command line still naming its flag
// gets the unknown-flag error, at any fidelity and under `--release`, as
// `postretro dist` passes a recipe's args to `prl-build --release`.
#[test]
fn the_retired_reach_flag_is_an_unknown_argument() {
    for flags in [
        &["--reflection-probe-reach", "40"][..],
        &["--bake-fidelity", "low", "--reflection-probe-reach", "40"][..],
        &["--release", "--no-tui", "--reflection-probe-reach", "40"][..],
    ] {
        let error = parse(flags)
            .map(|_| ())
            .expect_err("an unknown argument")
            .to_string();
        assert_eq!(
            error, "unexpected argument: --reflection-probe-reach",
            "{flags:?}"
        );
    }
}
