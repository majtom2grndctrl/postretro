//! The built binaries the process tests run.
//!
//! See: context/lib/testing_guide.md

use std::path::{Path, PathBuf};

pub fn postretro() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_postretro"))
}

/// The built `prl-build`. The verbs take the one in their own folder.
pub fn prl_build() -> PathBuf {
    let binary = postretro_test_built_binary::built_binary("prl-build");
    assert_eq!(binary.parent(), postretro().parent());
    binary
}
