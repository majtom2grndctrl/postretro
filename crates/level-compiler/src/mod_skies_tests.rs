// What keeps a mod's sky module from being read: each warns and leaves no
// document, and none stops the build.
// See: context/lib/resource_management.md §4.9

use log::Level;
use postretro_test_log_capture::LogCapture;

use super::*;

fn mod_with(files: &[(&str, &str)]) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for (name, text) in files {
        std::fs::write(root.path().join(name), text).unwrap();
    }
    root
}

fn scripts_build() -> Option<PathBuf> {
    Some(postretro_test_built_binary::built_binary("scripts-build"))
}

const UNREAD: &str = "cannot read the mod's skies: ";

#[test]
fn a_mod_with_no_sky_module_asks_for_no_compiler_and_says_nothing() {
    let root = mod_with(&[]);
    let logs = LogCapture::start();
    let read = mod_skies_with(root.path(), || panic!("nothing to evaluate"));
    assert!(read.is_none());
    logs.assert_nothing_above(Level::Info);
}

#[test]
fn a_sky_module_is_read_through_scripts_build_in_both_languages() {
    for (name, source) in [
        ("skies.ts", "export default [{ name: \"rooftop\" }];"),
        ("skies.luau", "return { { name = \"rooftop\" } }"),
    ] {
        let root = mod_with(&[(name, source)]);
        let document = mod_skies_with(root.path(), scripts_build).expect(name);
        assert!(document.lists("rooftop"), "{name}");
    }
}

#[test]
fn a_missing_or_stale_scripts_build_warns() {
    let root = mod_with(&[("skies.luau", "return {}")]);
    // A sidecar from before skies refuses the flag, as any failing one does:
    // the test binary itself stands in for one.
    let old = std::env::current_exe().unwrap();
    for scripts_build in [
        None,
        Some(root.path().join("no-such-scripts-build")),
        Some(old),
    ] {
        let logs = LogCapture::start();
        assert!(mod_skies_with(root.path(), || scripts_build).is_none());
        logs.assert_logged_once(Level::Warn, UNREAD);
    }
}

#[test]
fn a_module_that_throws_or_yields_no_list_warns() {
    for (name, source, said) in [
        (
            "skies.ts",
            "throw new Error(\"no sky today\"); export default [];",
            "no sky today",
        ),
        ("skies.luau", "error(\"no sky today\")", "no sky today"),
        ("skies.luau", "return 4", "holds no `skies` list"),
    ] {
        let root = mod_with(&[(name, source)]);
        let logs = LogCapture::start();
        assert!(
            mod_skies_with(root.path(), scripts_build).is_none(),
            "{source}"
        );
        logs.assert_logged_once(Level::Warn, said);
    }
}

#[test]
fn a_mod_with_both_sky_modules_warns_and_reads_neither() {
    let root = mod_with(&[("skies.ts", ""), ("skies.luau", "")]);
    let logs = LogCapture::start();
    assert!(mod_skies_with(root.path(), || panic!("nothing to evaluate")).is_none());
    logs.assert_logged_once(Level::Warn, "both skies.ts and skies.luau");
}
