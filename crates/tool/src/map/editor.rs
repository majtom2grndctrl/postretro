//! Whether TrenchBroom is running, so a write can warn that the editor will
//! not reload the map it changed. Detection warns and never refuses.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Detection {
    Running,
    NotRunning,
    /// This platform has no probe, or the probe could not run.
    Unavailable,
}

/// Answers whether a TrenchBroom process runs on this machine. An
/// implementor never refuses and never panics: a probe it cannot run
/// answers `Unavailable`. Tests substitute a fixed answer.
pub(crate) trait Detector {
    fn detect(&self) -> Detection;
}

/// The host's process list.
pub(crate) struct System;

impl Detector for System {
    fn detect(&self) -> Detection {
        probe()
    }
}

/// The line a write prints for `detection`, if any, without the
/// `postretro map: <file>: ` prefix.
pub(crate) fn write_notice(detection: Detection) -> Option<String> {
    match detection {
        Detection::Running => Some(
            "warning: TrenchBroom is running, and it does not reload a map changed on disk. \
             If it has this map open, reopen the map there before saving, or that save \
             undoes this write."
                .to_string(),
        ),
        Detection::NotRunning => None,
        Detection::Unavailable => Some(
            "note: TrenchBroom detection is unavailable on this system. If TrenchBroom has \
             this map open, reopen the map there before saving."
                .to_string(),
        ),
    }
}

/// Whether a process's command or image name is TrenchBroom's: its file
/// name starts with `trenchbroom`, any case. That covers `TrenchBroom`,
/// the macOS bundle's binary, `TrenchBroom.exe`, a Linux AppImage's name and
/// the kernel's 15-byte truncation of it.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn names_trenchbroom(command: &str) -> bool {
    let name = command
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    name.to_ascii_lowercase().starts_with("trenchbroom")
}

/// Every `/proc/<pid>`: its `comm`, then the file name of its first
/// `cmdline` argument. A process that exits mid-scan, or whose files are
/// not readable, is skipped.
#[cfg(target_os = "linux")]
fn probe() -> Detection {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Detection::Unavailable;
    };
    for entry in entries.flatten() {
        let is_process = entry
            .file_name()
            .to_str()
            .is_some_and(|name| !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()));
        if !is_process {
            continue;
        }
        let folder = entry.path();
        if let Ok(comm) = std::fs::read_to_string(folder.join("comm"))
            && names_trenchbroom(&comm)
        {
            return Detection::Running;
        }
        if let Ok(cmdline) = std::fs::read(folder.join("cmdline")) {
            let first = cmdline.split(|&byte| byte == 0).next().unwrap_or_default();
            if names_trenchbroom(&String::from_utf8_lossy(first)) {
                return Detection::Running;
            }
        }
    }
    Detection::NotRunning
}

/// `ps` lists each process's executable path.
#[cfg(target_os = "macos")]
fn probe() -> Detection {
    listed(
        std::process::Command::new("ps").args(["-A", "-o", "comm="]),
        names_trenchbroom,
    )
}

/// `tasklist` lists one CSV row per process, the image name first.
#[cfg(target_os = "windows")]
fn probe() -> Detection {
    listed(
        std::process::Command::new("tasklist").args(["/FO", "CSV", "/NH"]),
        |row| {
            row.trim_start()
                .strip_prefix('"')
                .and_then(|rest| rest.split('"').next())
                .is_some_and(names_trenchbroom)
        },
    )
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
fn probe() -> Detection {
    Detection::Unavailable
}

/// Run a process-listing command and test each line of its output.
#[cfg(any(target_os = "macos", target_os = "windows"))]
fn listed(command: &mut std::process::Command, matches: impl Fn(&str) -> bool) -> Detection {
    use std::process::Stdio;
    let Ok(output) = command.stdin(Stdio::null()).stderr(Stdio::null()).output() else {
        return Detection::Unavailable;
    };
    if !output.status.success() {
        return Detection::Unavailable;
    }
    if String::from_utf8_lossy(&output.stdout).lines().any(matches) {
        Detection::Running
    } else {
        Detection::NotRunning
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A detector with a fixed answer: the seam a write's tests use.
    struct Fixed(Detection);

    impl Detector for Fixed {
        fn detect(&self) -> Detection {
            self.0
        }
    }

    #[test]
    fn write_notice_warns_while_trenchbroom_runs_and_notes_unavailable_detection() {
        let running = write_notice(Fixed(Detection::Running).detect()).expect("a warning");
        assert!(
            running.starts_with("warning: TrenchBroom is running"),
            "{running}"
        );
        assert!(running.contains("does not reload"), "{running}");

        assert_eq!(write_notice(Fixed(Detection::NotRunning).detect()), None);

        let unavailable = write_notice(Fixed(Detection::Unavailable).detect()).expect("a note");
        assert!(unavailable.starts_with("note: "), "{unavailable}");
        assert!(
            unavailable.contains("detection is unavailable"),
            "{unavailable}"
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    #[test]
    fn trenchbroom_process_names_match_on_every_platform_form() {
        for name in [
            "TrenchBroom",
            "trenchbroom\n",
            "/Applications/TrenchBroom.app/Contents/MacOS/TrenchBroom",
            "TrenchBroom.exe",
            r"C:\Program Files\TrenchBroom\TrenchBroom.exe",
            "/home/me/TrenchBroom-Linux-x86_64-v2026.2-Release.AppImage",
            "TrenchBroom-Lin",
        ] {
            assert!(names_trenchbroom(name), "{name}");
        }
        for name in [
            "postretro",
            "/usr/bin/vim",
            "/opt/trenchbroom/bin/helper",
            "",
        ] {
            assert!(!names_trenchbroom(name), "{name}");
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn system_detector_reads_the_process_list_on_linux() {
        let detection = System.detect();
        assert!(
            matches!(detection, Detection::Running | Detection::NotRunning),
            "{detection:?}"
        );
    }
}
