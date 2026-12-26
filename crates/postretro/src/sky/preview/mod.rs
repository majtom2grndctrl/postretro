// Live preview of a level's skies: a saved sky script or image reaches the running level.
// See: context/lib/resource_management.md §4.9, Live preview · §9

//! A development engine's alone, compiled out of a release one. A thread of its
//! own polls the files the level's skies are read from, evaluates the sky module
//! and assembles it with the compiler's own code, and the frame loop hands the
//! renderer the new section. It is each peer's own: it touches no wire, no
//! replicated value and no control's value.

mod place;
mod reader;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, SystemTime};

use reader::{PreviewLevel, Reader, SkyRead};

/// How often the files are looked at. A save is taken once they hold still for
/// one more look, so an editor's half-written file is not read.
const POLL: Duration = Duration::from_millis(200);

/// One level's preview. Dropping it stops its thread.
#[derive(Debug)]
pub(super) struct SkyPreview {
    reads: Receiver<SkyRead>,
    _stop: Sender<()>,
}

impl SkyPreview {
    /// `None` where there is nothing to watch: a level with no sky in a mod with
    /// no sky module. A save later than `since` that the level was loaded over
    /// is applied at once, so a level restart keeps what was being tried.
    fn start(mod_root: &Path, level: PreviewLevel, since: SystemTime) -> Option<Self> {
        if !level.shows_a_sky() && !reader::has_sky_module(mod_root) {
            return None;
        }
        let (read_tx, reads) = mpsc::channel();
        let (stop, stop_rx) = mpsc::channel();
        let reader = Reader::new(mod_root.to_path_buf(), level);
        let spawned = std::thread::Builder::new()
            .name("postretro-sky-preview".to_owned())
            .spawn(move || watch(reader, since, &read_tx, &stop_rx));
        if let Err(error) = spawned {
            log::warn!("[SkyPreview] no live preview: cannot start its thread: {error}");
            return None;
        }
        Some(Self { reads, _stop: stop })
    }

    /// Every read finished since the last call, oldest first.
    fn finished(&self) -> impl Iterator<Item = SkyRead> + '_ {
        self.reads.try_iter()
    }
}

/// What each file was when last looked at: `None` for one that is not there.
type Seen = BTreeMap<PathBuf, Option<(SystemTime, u64)>>;

fn look(reader: &Reader) -> Seen {
    reader
        .watched()
        .into_iter()
        .map(|path| {
            let state = std::fs::metadata(&path)
                .ok()
                .and_then(|held| Some((held.modified().ok()?, held.len())));
            (path, state)
        })
        .collect()
}

fn changed_since(seen: &Seen, since: SystemTime) -> bool {
    seen.values()
        .flatten()
        .any(|&(modified, _)| modified > since)
}

/// The next look to compare with, after a read that `began` then, so a save
/// made while reading is still seen: the files looked at `before` it as they
/// were, and one it found for the first time as it is `now`, unless saved since.
/// That one is held as missing, which reads it once more.
fn after_read(before: &Seen, began: SystemTime, mut now: Seen) -> Seen {
    for (path, state) in &mut now {
        *state = match before.get(path) {
            Some(&seen) => seen,
            None => state.filter(|&(modified, _)| modified < began),
        };
    }
    now
}

fn watch(mut reader: Reader, since: SystemTime, reads: &Sender<SkyRead>, stop: &Receiver<()>) {
    let waited = || matches!(stop.recv_timeout(POLL), Err(RecvTimeoutError::Timeout));

    // The first read learns which files to watch and what the mod's skies are.
    // It changes nothing unless a save is newer than the engine's run.
    let (before, began) = (look(&reader), SystemTime::now());
    let first = reader.read();
    let mut seen = after_read(&before, began, look(&reader));
    if changed_since(&seen, since) {
        if reads.send(first).is_err() {
            return;
        }
    } else if first.section.is_none() {
        // What keeps the module from being read is worth saying once.
        for warning in first.warnings {
            log::warn!("[SkyPreview] {warning}");
        }
    }

    while waited() {
        let mut now = look(&reader);
        if now == seen {
            continue;
        }
        loop {
            if !waited() {
                return;
            }
            let next = look(&reader);
            if next == now {
                break;
            }
            now = next;
        }
        let began = SystemTime::now();
        let read = reader.read();
        seen = after_read(&now, began, look(&reader));
        if reads.send(read).is_err() {
            return;
        }
    }
}

/// Starts the preview of the level just installed, in place of the last one's.
pub(super) fn install(app: &mut crate::App) {
    // Tests drive the reader themselves, without a thread or `scripts-build`.
    if cfg!(test) {
        return;
    }
    static STARTED: OnceLock<SystemTime> = OnceLock::new();
    let since = *STARTED.get_or_init(SystemTime::now);
    let Some(level) = app.level.as_ref().map(PreviewLevel::of) else {
        return;
    };
    app.presentation.sky_controls.preview = SkyPreview::start(&app.content_root, level, since);
}

/// Once a frame, before anything is staged for the frame's uploads: warns what
/// the reads said and gives the renderer the newest sky among them.
pub(super) fn poll(app: &mut crate::App) {
    let Some(preview) = app.presentation.sky_controls.preview.as_ref() else {
        return;
    };
    let mut newest = None;
    for read in preview.finished() {
        for warning in read.warnings {
            log::warn!("[SkyPreview] {warning}");
        }
        newest = read.section.or(newest);
    }
    let (Some(section), Some(renderer)) = (newest, app.renderer.as_mut()) else {
        return;
    };
    if renderer.replace_level_sky(&section) {
        app.presentation.sky_controls.follow_sky(&section);
        log::info!("[SkyPreview] the running sky is updated");
    }
}
