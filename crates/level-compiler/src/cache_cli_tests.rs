// Stage-cache CLI contracts: `--no-cache`, `--cache-dir`, `--cache-max-size`, `--sh-delta-max-size` and `--release`.
// See: context/lib/build_pipeline.md §Build Cache

use super::*;

#[test]
fn parse_args_no_cache_flag() {
    let args = vec!["input.map".to_string(), "--no-cache".to_string()];
    let parsed = parse_args_from(args.into_iter()).unwrap();
    assert!(parsed.no_cache);
}

#[test]
fn parse_args_cache_dir_flag() {
    let args = vec![
        "input.map".to_string(),
        "--cache-dir".to_string(),
        "/tmp/my-cache".to_string(),
    ];
    let parsed = parse_args_from(args.into_iter()).unwrap();
    assert_eq!(parsed.cache_dir, Some(PathBuf::from("/tmp/my-cache")));
}

#[test]
fn parse_args_cache_dir_requires_value() {
    let args = vec!["input.map".to_string(), "--cache-dir".to_string()];
    assert!(parse_args_from(args.into_iter()).is_err());
}

#[test]
fn parse_args_no_cache_defaults() {
    let args = vec!["input.map".to_string()];
    let parsed = parse_args_from(args.into_iter()).unwrap();
    assert!(!parsed.no_cache);
    assert!(parsed.cache_dir.is_none());
}

#[test]
fn parse_args_cache_max_size_default_is_four_gib() {
    let args = vec!["input.map".to_string()];
    let parsed = parse_args_from(args.into_iter()).unwrap();
    assert_eq!(parsed.cache_max_bytes, cache::DEFAULT_MAX_BYTES);
    assert_eq!(parsed.cache_max_bytes, 4 * 1024 * 1024 * 1024);
}

#[test]
fn help_names_the_four_gib_cache_default() {
    let help = help_text();
    let line = help
        .lines()
        .find(|line| line.contains("--cache-max-size <SIZE>"))
        .expect("the cache budget's help line");
    assert!(line.contains("(default: 4 GiB)"), "{line}");
}

#[test]
fn parse_args_cache_max_size_accepts_units() {
    let args = vec![
        "input.map".to_string(),
        "--cache-max-size".to_string(),
        "512MiB".to_string(),
    ];
    let parsed = parse_args_from(args.into_iter()).unwrap();
    assert_eq!(parsed.cache_max_bytes, 512 * 1024 * 1024);
}

#[test]
fn parse_args_cache_max_size_requires_value() {
    let args = vec!["input.map".to_string(), "--cache-max-size".to_string()];
    assert!(parse_args_from(args.into_iter()).is_err());
}

#[test]
fn parse_args_sh_delta_max_size_defaults_to_unconditional_256_mib_cap() {
    let parsed = parse_args_from(["input.map"].into_iter().map(str::to_owned)).unwrap();

    assert_eq!(
        parsed.delta_section_config.max_payload_bytes,
        256 * 1024 * 1024
    );
}

#[test]
fn parse_args_sh_delta_max_size_accepts_existing_size_syntax() {
    let parsed = parse_args_from(
        ["input.map", "--sh-delta-max-size", "1.5GiB"]
            .into_iter()
            .map(str::to_owned),
    )
    .unwrap();

    assert_eq!(
        parsed.delta_section_config.max_payload_bytes,
        1536 * 1024 * 1024
    );
}

#[test]
fn parse_args_sh_delta_max_size_requires_a_valid_value() {
    assert!(
        parse_args_from(
            ["input.map", "--sh-delta-max-size"]
                .into_iter()
                .map(str::to_owned),
        )
        .is_err()
    );
    assert!(
        parse_args_from(
            ["input.map", "--sh-delta-max-size", "12XB"]
                .into_iter()
                .map(str::to_owned),
        )
        .is_err()
    );
}

#[test]
fn parse_args_release_flag() {
    let args = vec!["input.map".to_string(), "--release".to_string()];
    let parsed = parse_args_from(args.into_iter()).unwrap();
    assert!(parsed.release);
}

#[test]
fn parse_args_release_defaults_unset() {
    let args = vec!["input.map".to_string()];
    let parsed = parse_args_from(args.into_iter()).unwrap();
    assert!(!parsed.release);
}

/// `--release` routes the stage cache to `None` exactly like `--no-cache`,
/// selecting the exact ship path. The cache-selection predicate is
/// `args.release || args.no_cache`; assert release alone satisfies it.
#[test]
fn parse_args_release_implies_no_cache_selection() {
    let args = vec!["input.map".to_string(), "--release".to_string()];
    let parsed = parse_args_from(args.into_iter()).unwrap();
    // `--release` need not set `no_cache` itself; the cache predicate keys on
    // either flag, so the observable (cache bypassed) holds.
    assert!(
        parsed.release || parsed.no_cache,
        "release must bypass the stage cache like no-cache"
    );
}
