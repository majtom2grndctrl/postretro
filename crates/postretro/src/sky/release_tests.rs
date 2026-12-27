// A release engine holds no live preview, evaluates no sky and decodes no PNG for one.
// Run with `cargo test --release -p postretro-engine -- a_release_engine`.
// See: context/plans/in-progress/living-sky/index.md (Acceptance, the preview row)

use std::process::Command;

/// Compiles only where neither the preview module nor the sky evaluator does:
/// with either present its name is taken twice, and using it does not build.
#[cfg(not(debug_assertions))]
#[test]
fn a_release_engine_holds_no_sky_read() {
    mod stand_in {
        pub mod preview {
            pub const SHIPPED: bool = false;
        }
        pub mod sky_module {
            pub const SHIPPED: bool = false;
        }
    }
    use super::*;
    use postretro_scripting_core::*;
    use stand_in::*;

    assert!(!preview::SHIPPED);
    assert!(!sky_module::SHIPPED);
}

/// A test build turns `png` on through other crates' test support, so the
/// shipped engine's own dependencies are asked of Cargo.
#[test]
fn a_release_engine_is_built_without_sky_png_decoding() {
    let tree = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "--package",
            "postretro-engine",
            "--edges",
            "normal,features",
            "--invert",
            "postretro-sky",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo runs");
    assert!(
        tree.status.success(),
        "{}",
        String::from_utf8_lossy(&tree.stderr)
    );
    let tree = String::from_utf8_lossy(&tree.stdout);
    assert!(tree.contains("postretro-sky"), "{tree}");
    assert!(!tree.contains("postretro-sky feature \"png\""), "{tree}");
}
