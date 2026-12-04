// Runs one test's body alone in a fresh copy of its own test binary.
// See: context/lib/testing_guide.md §Resource bounds
#![deny(unsafe_code)]

use std::ffi::OsStr;
use std::process::Command;

/// Set in the child process to the libtest path of the one test it runs.
const MARKER: &str = "POSTRETRO_ALLOC_PROBE_ALONE";
/// Printed by the child once the body returns; the parent requires it, so a
/// child that ran no test (a mistyped name) fails instead of passing empty.
const FINISHED: &str = "alloc_probe: alone-in-process body finished:";

/// Whether this process was started by [`run_alone_in_process`].
pub(super) fn running_alone_in_process() -> bool {
    std::env::var_os(MARKER).is_some()
}

/// Run `body` alone in its own process, so process-wide counters
/// ([`PeakWindow`](super::PeakWindow)) see no other test's threads.
///
/// Call it as the whole of a `#[test]`, passing `module_path!()` and the test
/// function's own name. In the test-suite process it re-executes the current
/// test binary on that one test (`--exact --include-ignored
/// --test-threads=1 --nocapture`) with a marker set, forwards the child's
/// output, and panics unless the child exits successfully having finished the
/// body. In that child, it runs `body` directly and never spawns again.
pub fn run_alone_in_process(module_path: &str, test_name: &str, body: impl FnOnce()) {
    let test_path = libtest_path(module_path, test_name);
    match std::env::var_os(MARKER) {
        Some(marker) => {
            assert_eq!(
                marker,
                OsStr::new(&test_path),
                "alloc_probe: run_alone_in_process for {test_path} inside a child started for \
                 another test; check the test name passed"
            );
            body();
            // Own line: with one test thread libtest has already written
            // `test <path> ... ` without a newline.
            println!("\n{FINISHED} {test_path}");
        }
        None => run_child(&test_path),
    }
}

/// libtest names a test by its path below the crate root; `module_path!()`
/// leads with the crate name.
fn libtest_path(module_path: &str, test_name: &str) -> String {
    match module_path.split_once("::") {
        Some((_crate_name, module)) => format!("{module}::{test_name}"),
        None => test_name.to_owned(),
    }
}

fn run_child(test_path: &str) {
    let exe = std::env::current_exe().expect("alloc_probe: locate the current test binary");
    let output = Command::new(&exe)
        .args([
            test_path,
            "--exact",
            "--include-ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(MARKER, test_path)
        .output()
        .unwrap_or_else(|err| panic!("alloc_probe: spawn {} failed: {err}", exe.display()));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // Forwarded so the child's reported figures reach the parent's output.
    print!("{stdout}");
    eprint!("{stderr}");
    let finished = stdout
        .lines()
        .any(|line| line.trim() == format!("{FINISHED} {test_path}"));
    assert!(
        output.status.success() && finished,
        "alloc_probe: alone-in-process run of {test_path} failed (status {}, body finished: \
         {finished}); its output is above",
        output.status
    );
}

#[cfg(test)]
mod tests {
    use super::libtest_path;

    #[test]
    fn libtest_path_drops_the_crate_name() {
        assert_eq!(
            libtest_path("prl_build::alloc_probe_tests", "peak"),
            "alloc_probe_tests::peak"
        );
        assert_eq!(libtest_path("postretro_sim", "peak"), "peak");
    }

    /// A mistyped name runs no test in the child; the parent must not pass.
    #[test]
    #[should_panic(expected = "alone-in-process run of")]
    fn a_child_that_runs_no_test_fails() {
        super::run_alone_in_process(module_path!(), "no_such_test", || {});
    }
}
