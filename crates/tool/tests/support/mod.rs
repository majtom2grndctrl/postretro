//! The built binaries the process tests run.
//!
//! See: context/lib/testing_guide.md

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

pub fn postretro() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_postretro"))
}

/// `prl-build` beside the built `postretro`, built there once per test run
/// so the compiler under test is never a stale one.
pub fn prl_build() -> PathBuf {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let folder = postretro().parent().expect("the binary's folder");
            let profile = folder.file_name().and_then(|name| name.to_str());
            let target = folder.parent().expect("the target folder");
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let mut build = Command::new(cargo);
            build
                .args([
                    "build",
                    "-p",
                    "postretro-level-compiler",
                    "--bin",
                    "prl-build",
                ])
                .arg("--target-dir")
                .arg(target);
            if profile == Some("release") {
                build.arg("--release");
            }
            assert!(
                build.status().expect("cargo runs").success(),
                "prl-build builds"
            );
            folder.join(format!("prl-build{}", std::env::consts::EXE_SUFFIX))
        })
        .clone()
}
