//! A playback record's write: once to its path, by staged rename, a failed
//! rename keeping the staged file, and a file the launch overwrite check
//! accepts. Split from `tests.rs`; its fixtures are in scope.
//! See: context/lib/testing_guide.md

use super::*;

#[test]
fn playback_record_writes_once_to_its_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.playback.json");
    let mut record = PlaybackRecord::new(&args(0), &pose_file(90.0, 1));
    record.push_row(plan(RowKind::Route, 0), None, UNMARKED, no_fill());
    record.write(&path).unwrap();
    let written: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(written["rows"].as_array().unwrap().len(), 1);
    let missing_dir = dir.path().join("absent").join("run.json");
    assert!(record.write(&missing_dir).unwrap_err().contains("absent"));
}

#[test]
fn playback_record_write_is_a_staged_rename() {
    // A kill between the staged write and the rename leaves no partial file
    // at the record path and the earlier record whole; the rename then puts
    // the new record in place in one step and leaves no staged file.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.playback.json");
    let mut earlier = PlaybackRecord::new(&args(0), &pose_file(90.0, 1));
    earlier.push_row(plan(RowKind::Route, 0), None, UNMARKED, no_fill());
    earlier.write(&path).unwrap();
    let earlier_bytes = std::fs::read(&path).unwrap();

    let mut record = PlaybackRecord::new(&args(0), &pose_file(90.0, 2));
    record.push_row(plan(RowKind::Route, 0), None, UNMARKED, no_fill());
    record.push_row(plan(RowKind::Route, 1), Some(9), UNMARKED, no_fill());
    let staged = record.stage(&path).unwrap();
    let staged_path = staged.staged_path().to_path_buf();
    assert_eq!(
        staged_path.parent(),
        path.parent(),
        "staged beside the record"
    );
    assert_ne!(staged_path, path);
    // The kill: the process ends here, the rename never runs.
    std::mem::forget(staged);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        earlier_bytes,
        "the earlier record stays whole"
    );
    let staged_json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&staged_path).unwrap()).unwrap();
    assert_eq!(
        staged_json["rows"].as_array().unwrap().len(),
        2,
        "the staged file is the whole record, flushed"
    );

    // A later run publishes over both.
    record.write(&path).unwrap();
    let written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(written["rows"].as_array().unwrap().len(), 2);
    assert_eq!(written["header"]["schema"], SCHEMA);
    let left: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(
        left,
        [path.file_name().unwrap()],
        "the publish renamed its own staged file away"
    );

    // A first run killed before its rename leaves no file at the path.
    let fresh = dir.path().join("fresh.playback.json");
    std::mem::forget(record.stage(&fresh).unwrap());
    assert!(!fresh.exists(), "no partial record at the path");
}

#[test]
fn playback_record_failed_rename_keeps_the_staged_record_and_names_it() {
    // A directory at the record path refuses the rename on every platform.
    // The staged file is the whole run: it stays, and the error says where.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.playback.json");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("occupant"), b"x").unwrap();
    let mut record = PlaybackRecord::new(&args(0), &pose_file(90.0, 2));
    record.push_row(plan(RowKind::Route, 0), None, UNMARKED, no_fill());
    record.push_row(plan(RowKind::Route, 1), Some(9), UNMARKED, no_fill());
    let staged = record.stage(&path).unwrap();
    let staged_path = staged.staged_path().to_path_buf();
    let error = staged.publish().unwrap_err();
    assert!(
        error.contains(&staged_path.display().to_string()),
        "the error names the kept record: {error}"
    );
    let kept: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&staged_path).expect("the staged record stays"))
            .unwrap();
    assert_eq!(kept["rows"].as_array().unwrap().len(), 2);
    assert_eq!(kept["header"]["schema"], SCHEMA);
}

#[test]
fn playback_record_written_file_passes_the_launch_overwrite_check() {
    // The launch check identifies a record by its opening bytes alone: the
    // header first, its schema as the header's first field. Reordered
    // fields would leave the next run refusing to overwrite this file.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("run.playback.json");
    let mut record = PlaybackRecord::new(&args(0), &pose_file(90.0, 1));
    record.push_row(plan(RowKind::Route, 0), None, UNMARKED, no_fill());
    record.write(&path).unwrap();
    assert_eq!(
        crate::playback::args::check_report_path(
            std::path::Path::new("run.playback.json"),
            std::path::Path::new("cp.txt"),
            dir.path(),
        ),
        Ok(()),
        "the next run may overwrite a written record"
    );
}
