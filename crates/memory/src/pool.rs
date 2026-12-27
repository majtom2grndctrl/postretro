// Pool rows: a streaming pool's physical capacity, live, mandatory, high-water and free room,
// all in physical bytes, and the high-water each pool keeps between window snapshots.
// See: context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::row::Family;
use crate::total::Amount;

/// Free runs a row lists one by one; past this it states only the count,
/// largest and total, and still lists the tail.
pub const FREE_RUNS_LISTED: usize = 32;

/// A peak kept beside what it measures: raised as allocations land, read
/// without moving it, and reset only by the window snapshot that takes it.
///
/// Raising it is one atomic max, so upkeep allocates nothing and a reader
/// needs no `&mut`. Only [`HighWater::take`] moves the baseline: the dev
/// panel and live reads peek, so they never shorten a window's peak. It
/// counts its takes, so a peek can say which baseline it read from
/// ([`HighWater::since`]).
#[derive(Debug, Default)]
pub struct HighWater {
    peak: AtomicU64,
    takes: AtomicU64,
}

/// What a pool's high-water counts from. A peek reports the peak since this
/// baseline; a window take reports it, then moves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "since")]
pub enum HighWaterSince {
    /// No window snapshot has taken it: the peak counts from its creation, a
    /// pool's with its level's streaming state, the ledger's with the device.
    Created,
    /// The peak counts from the `takes`-th window snapshot that read it (for
    /// a pool, that listed it). Camera-route playback's memory windows are
    /// the only takers, the span before the first row counting as the first.
    WindowTake { takes: u64 },
}

/// How a snapshot reads each pool's high-water and the ledger's peaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HighWaterRead {
    /// The peak since the last window snapshot; the baseline stays.
    #[default]
    Peek,
    /// A window snapshot: the peak since the previous one, then the
    /// baseline resets to what each pool holds now.
    TakeWindow,
}

impl HighWater {
    pub const fn new() -> HighWater {
        HighWater {
            peak: AtomicU64::new(0),
            takes: AtomicU64::new(0),
        }
    }

    /// Raise the peak to `value` if it is higher.
    pub fn observe(&self, value: u64) {
        self.peak.fetch_max(value, Ordering::Relaxed);
    }

    /// The peak since the last [`HighWater::take`], baseline unmoved.
    pub fn peak(&self) -> u64 {
        self.peak.load(Ordering::Relaxed)
    }

    /// The peak since the last take, at least `current`; the next window
    /// starts from `current`, what the pool holds as this one closes.
    pub fn take(&self, current: u64) -> u64 {
        self.takes.fetch_add(1, Ordering::Relaxed);
        self.peak.swap(current, Ordering::Relaxed).max(current)
    }

    /// The baseline the peak counts from now. Read it before a take: the
    /// peak a take returns counts from the baseline the take replaces.
    ///
    /// `takes` and `peak` are separate relaxed atomics, and the pair is not
    /// read atomically: a peek on another thread racing a take could pair
    /// the old baseline with the reset peak. Every reader is on the
    /// renderer's thread today (the `Renderer` is not `Sync`), so none does.
    pub fn since(&self) -> HighWaterSince {
        match self.takes.load(Ordering::Relaxed) {
            0 => HighWaterSince::Created,
            takes => HighWaterSince::WindowTake { takes },
        }
    }

    /// The peak as `read` asks for it, never below `current`.
    pub fn read(&self, read: HighWaterRead, current: u64) -> u64 {
        match read {
            HighWaterRead::Peek => self.peak().max(current),
            HighWaterRead::TakeWindow => self.take(current),
        }
    }
}

/// Which streaming pool a [`Pool`] describes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum PoolId {
    /// The SH dense atlas: every dense texture, one slot at a time.
    ShDense,
    /// One SH sparse family, by its level section id.
    ShSparse { section: u32 },
    /// The mover probe channel's pooled tables (level section id 57), direct
    /// and bounce: cell payloads placed as their clusters arrive.
    ShMoverTables,
    /// The streamed lightmap pool: irradiance and direction.
    Lightmap,
    /// The streamed shadowmask pool.
    LightmapMask,
}

/// Which part of a pool a [`PoolRow`] covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoolPart {
    /// Dense slots: one slot is one 8×8 tile in every dense texture.
    Slots,
    /// Sparse entries: the entry buffer and the compaction entry tail.
    Entries,
    /// The sparse f16 tile buffer.
    Tiles,
    /// Pooled table words: cell payloads in a growable table.
    Tables,
    /// A layered pool's usable layers.
    Layers,
    /// A layered pool's spare layer, which a repack stages moves through.
    Spare,
}

/// One streaming pool's active generation as rows, with its retiring
/// generation apart. The rows' capacities sum to the active generation's
/// bytes, except where the pool's owner cannot split them: a lightmap pool
/// whose texture and model disagree on layers lists no spare row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pool {
    pub pool: PoolId,
    pub family: Family,
    pub rows: Vec<PoolRow>,
    /// Bytes a grown-out generation holds until its submitted work is done.
    pub retiring_bytes: u64,
    /// The peak of active, retiring and growing bytes since the window
    /// baseline: a generation asked for and not yet live counts with the
    /// active and retiring ones, so growth that retired inside a window
    /// still shows.
    pub footprint_high_water_bytes: u64,
    /// The baseline this pool's high-water figures count from, as it stood
    /// before this read: a peeking reader cannot otherwise tell a peak since
    /// the level's load from one since the last playback memory window.
    pub high_water_since: HighWaterSince,
}

impl Pool {
    /// Bytes the active generation holds: every row's capacity.
    pub fn capacity_bytes(&self) -> u64 {
        self.rows.iter().map(|row| row.capacity_bytes).sum()
    }
}

/// One part of a pool, every figure in physical bytes of the device's own
/// buffers and textures: `live <= high_water <= capacity`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolRow {
    pub part: PoolPart,
    pub capacity_bytes: u64,
    /// Bytes allocations hold, whole slots and aligned extents.
    pub live_bytes: u64,
    /// The part of `live_bytes` the pool holds for itself, such as a
    /// sentinel entry: reserved, never free.
    pub reserved_bytes: u64,
    /// Bytes the mandatory set takes in this part, resident or not; the
    /// reason when the reader named no mandatory set.
    pub mandatory: Amount,
    /// The live peak since the window baseline, at most `capacity_bytes`.
    pub high_water_bytes: u64,
    pub room: PoolRoom,
}

/// Where a row's free bytes are.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "layout")]
pub enum PoolRoom {
    /// A first-fit range allocator's free runs.
    Runs(FreeRuns),
    /// A layered pool's free whole layers and headroom.
    Layers(LayerRoom),
    /// The spare layer: never free, never live.
    Spare,
    /// Free bytes whose runs the row's owner does not expose:
    /// `capacity - live`.
    Unlisted { free_bytes: u64 },
}

/// A range allocator's free room: every hole, plus one tail run. The tail is
/// the free run ending at the address high-water joined to the room above
/// it, up to the physical capacity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeRuns {
    /// Bytes of one allocation unit: a slot, an entry, an f16.
    pub unit_bytes: u64,
    pub count: u64,
    pub largest_bytes: u64,
    pub total_bytes: u64,
    pub tail_bytes: u64,
    /// Runs in address order, at most [`FREE_RUNS_LISTED`] holes, then the
    /// tail.
    pub runs: Vec<FreeRun>,
    pub listed_all: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeRun {
    pub offset_bytes: u64,
    pub bytes: u64,
    pub tail: bool,
}

impl FreeRuns {
    /// Free runs from an allocator in `unit_bytes` units: `holes` as
    /// `(start, len)` in address order, `address_high_water` the units it
    /// has addressed, `capacity_bytes` the physical bytes behind it.
    pub fn from_units(
        unit_bytes: u64,
        holes: impl IntoIterator<Item = (u64, u64)>,
        address_high_water: u64,
        capacity_bytes: u64,
    ) -> FreeRuns {
        let above = capacity_bytes.saturating_sub(address_high_water.saturating_mul(unit_bytes));
        let mut runs = Vec::new();
        let mut count = 0u64;
        let mut largest = 0u64;
        let mut total = 0u64;
        let mut tail = None;
        for (start, len) in holes {
            let run = FreeRun {
                offset_bytes: start * unit_bytes,
                bytes: len * unit_bytes,
                tail: false,
            };
            if start + len == address_high_water {
                tail = Some(run);
                continue;
            }
            count += 1;
            largest = largest.max(run.bytes);
            total += run.bytes;
            if runs.len() < FREE_RUNS_LISTED {
                runs.push(run);
            }
        }
        let listed_all = runs.len() as u64 == count;
        let tail = match tail {
            Some(run) => FreeRun {
                bytes: run.bytes + above,
                tail: true,
                ..run
            },
            None => FreeRun {
                offset_bytes: address_high_water * unit_bytes,
                bytes: above,
                tail: true,
            },
        };
        if tail.bytes > 0 {
            count += 1;
            largest = largest.max(tail.bytes);
            total += tail.bytes;
            runs.push(tail);
        }
        FreeRuns {
            unit_bytes,
            count,
            largest_bytes: largest,
            total_bytes: total,
            tail_bytes: tail.bytes,
            runs,
            listed_all,
        }
    }
}

/// A layered pool's room, in bytes of its own layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerRoom {
    pub layers: u32,
    pub layer_bytes: u64,
    /// Usable layers nothing is placed in and no room is held in.
    pub free_whole_layers: u32,
    pub free_whole_layer_bytes: u64,
    /// Room held for demand not yet placed.
    pub held_room_bytes: u64,
    /// Free bytes in the usable layers, held room left out.
    pub band_headroom_bytes: u64,
}

/// Words a report field name must not hold. A field naming a source-payload
/// figure (`payload`, `logical`, `source_`) has no place in a physical row,
/// and a ratio field (`ratio`, `percent`, `pct`, `fraction`, `utilization`)
/// would pair two figures: the rows state bytes and leave division to the
/// reader. The field scan in `tools/tests/test_playback_trace_memory.py`
/// checks the memory reducer's output against these same words, matched as
/// [`field_names_word`] does.
pub const SOURCE_FIGURE_FIELD_WORDS: [&str; 3] = ["payload", "logical", "source_"];
pub const RATIO_FIELD_WORDS: [&str; 5] = ["ratio", "percent", "pct", "fraction", "utilization"];

/// Whether `field` names `word` as one of its `_`-separated parts. A word
/// ending in `_` (`source_`) names a leading part: another part follows it,
/// so `source_bytes` names it and `source` does not. Parts, not substrings,
/// so `generation` does not name `ratio`. That test's scan matches the same
/// way.
pub fn field_names_word(field: &str, word: &str) -> bool {
    match word.strip_suffix('_') {
        Some(prefix) => field
            .rsplit_once('_')
            .is_some_and(|(head, _)| head.split('_').any(|part| part == prefix)),
        None => field.split('_').any(|part| part == word),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_runs_join_the_trailing_run_to_room_above() {
        // Dense, 64 B slots: holes at 2..4 and 9..10, a trailing free run
        // 14..16 at the address high-water 16, physical room for 20 slots.
        let runs = FreeRuns::from_units(64, [(2, 2), (9, 1), (14, 2)], 16, 20 * 64);
        assert_eq!(runs.count, 3);
        assert_eq!(
            runs.tail_bytes,
            (2 + 4) * 64,
            "trailing run joins the room above"
        );
        assert_eq!(runs.largest_bytes, 6 * 64);
        assert_eq!(runs.total_bytes, (2 + 1 + 6) * 64);
        assert_eq!(
            runs.runs,
            vec![
                FreeRun {
                    offset_bytes: 128,
                    bytes: 128,
                    tail: false
                },
                FreeRun {
                    offset_bytes: 576,
                    bytes: 64,
                    tail: false
                },
                FreeRun {
                    offset_bytes: 896,
                    bytes: 384,
                    tail: true
                },
            ]
        );
        assert!(runs.listed_all);

        // Sparse entries, 8 B each, sentinel at 0 never free: no trailing
        // run, so the tail is only the room above the high-water; the
        // buffer's rounding lands in it.
        let runs = FreeRuns::from_units(8, [(3, 1)], 5, 5 * 8 + 4);
        assert_eq!(runs.count, 2);
        assert_eq!(runs.tail_bytes, 4);
        assert_eq!(runs.runs[1].offset_bytes, 40);
        assert_eq!(runs.total_bytes, 12);

        // A full pool: no hole, no tail run.
        let full = FreeRuns::from_units(2, [], 10, 20);
        assert_eq!((full.count, full.total_bytes, full.tail_bytes), (0, 0, 0));
        assert!(full.runs.is_empty() && full.listed_all);

        // Past the listing bound the count stays whole and the tail listed.
        let holes: Vec<(u64, u64)> = (0..40).map(|hole| (hole * 2, 1)).collect();
        let many = FreeRuns::from_units(1, holes, 100, 110);
        assert_eq!(many.count, 41);
        assert_eq!(many.runs.len(), FREE_RUNS_LISTED + 1);
        assert!(many.runs.last().unwrap().tail);
        assert!(!many.listed_all);
        assert_eq!(many.total_bytes, 40 + 10);
    }

    // A window's peak keeps growth that retired before the window closed.
    #[test]
    fn high_water_take_keeps_growth_until_the_window_closes() {
        let footprint = HighWater::new();
        footprint.observe(1_000); // active only
        footprint.observe(1_000 + 3_000); // grown: 3,000 active beside 1,000 retiring
        // The retirement released: the pool now holds its grown generation.
        let current = 3_000;
        assert_eq!(footprint.read(HighWaterRead::TakeWindow, current), 4_000);
        // The next window starts from what the pool held at the close.
        assert_eq!(footprint.read(HighWaterRead::TakeWindow, current), 3_000);
    }

    // Peeks, as the dev panel and live reads make them, move no baseline:
    // the window still sees the peak they saw.
    #[test]
    fn high_water_peeks_move_no_baseline() {
        let live = HighWater::new();
        live.observe(700);
        live.observe(300);
        for _ in 0..3 {
            assert_eq!(live.read(HighWaterRead::Peek, 300), 700);
        }
        assert_eq!(live.peak(), 700);
        assert_eq!(live.take(300), 700);
        assert_eq!(live.read(HighWaterRead::Peek, 200), 300);
    }

    #[test]
    fn high_water_never_reads_below_current() {
        let live = HighWater::new();
        assert_eq!(live.read(HighWaterRead::Peek, 50), 50);
        assert_eq!(live.read(HighWaterRead::TakeWindow, 50), 50);
        std::thread::scope(|scope| {
            for thread in 0..4u64 {
                let live = &live;
                scope.spawn(move || {
                    for value in 0..1_000 {
                        live.observe(thread * 1_000 + value);
                    }
                });
            }
        });
        assert_eq!(live.peak(), 3_999);
    }

    // A peek names the baseline it read from: creation until a window takes
    // the peak, then the count of takes. The baseline read before a take is
    // the one the taken peak counts from.
    #[test]
    fn high_water_names_the_baseline_its_peak_counts_from() {
        let live = HighWater::new();
        live.observe(400);
        assert_eq!(live.since(), HighWaterSince::Created);
        assert_eq!(live.read(HighWaterRead::Peek, 100), 400);
        assert_eq!(live.since(), HighWaterSince::Created, "a peek moves none");
        let before = live.since();
        assert_eq!(live.read(HighWaterRead::TakeWindow, 100), 400);
        assert_eq!(before, HighWaterSince::Created, "the taken peak's baseline");
        assert_eq!(live.since(), HighWaterSince::WindowTake { takes: 1 });
        live.take(100);
        assert_eq!(live.since(), HighWaterSince::WindowTake { takes: 2 });
        let json = serde_json::to_value(live.since()).unwrap();
        assert_eq!(json["since"], "window_take");
        assert_eq!(json["takes"], 2);
    }

    #[test]
    fn field_names_word_matches_parts_as_the_reducer_does() {
        assert!(field_names_word("payload_bytes", "payload"));
        assert!(field_names_word("source_bytes", "source_"));
        assert!(field_names_word("peak_source_bytes", "source_"));
        assert!(!field_names_word("source", "source_"));
        assert!(!field_names_word("bytes_source", "source_"));
        assert!(!field_names_word("generation", "ratio"));
        assert!(!field_names_word("teleport_generation", "ratio"));
        assert!(field_names_word("fill_ratio", "ratio"));
    }

    /// Lowercase snake form of a CamelCase variant name, as `rename_all =
    /// "snake_case"` writes it.
    fn snake(name: &str) -> String {
        let mut out = String::new();
        for (index, c) in name.chars().enumerate() {
            if c.is_ascii_uppercase() && index > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        }
        out
    }

    /// The identifier `line` opens with, if any.
    fn leading_ident(line: &str) -> &str {
        let end = line
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .unwrap_or(line.len());
        &line[..end]
    }

    /// A field declaration's name: `[pub[(…)]] name: Type`.
    fn field_name(line: &str) -> Option<&str> {
        let line = line.trim();
        let line = match line.strip_prefix("pub") {
            Some(rest) if rest.starts_with('(') => rest.split_once(')')?.1.trim_start(),
            Some(rest) if rest.starts_with(' ') => rest.trim_start(),
            _ => line,
        };
        let name = leading_ident(line);
        let rest = &line[name.len()..];
        (!name.is_empty()
            && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
            && rest.starts_with(':')
            && !rest.starts_with("::"))
        .then_some(name)
    }

    /// A `struct` or `enum` declaration's keyword and name.
    fn type_declaration(line: &str) -> Option<(&'static str, &str)> {
        let line = match line.strip_prefix("pub") {
            Some(rest) if rest.starts_with('(') => rest.split_once(')')?.1.trim_start(),
            Some(rest) if rest.starts_with(' ') => rest.trim_start(),
            _ => line,
        };
        ["struct", "enum"].into_iter().find_map(|keyword| {
            let name = line.strip_prefix(keyword)?.strip_prefix(' ')?;
            Some((keyword, leading_ident(name)))
        })
    }

    /// Every name in `source` that can become a report's JSON key, with the
    /// type (or variant) it sits in: struct fields, enum variant fields,
    /// inline or on their own lines, serde tag names, and variant names in
    /// snake case, since an externally tagged variant is a key. Comment lines
    /// are skipped; the scan stops at the test module.
    fn report_keys(source: &str) -> Vec<(String, String)> {
        let mut keys = Vec::new();
        let mut owner = String::new();
        let mut variant = String::new();
        let mut is_enum = false;
        // Brace depth inside the current struct or enum body; 0 outside one.
        let mut depth = 0usize;
        for line in source.lines() {
            let line = line.trim();
            if line.starts_with("mod tests") {
                break;
            }
            if line.starts_with("//") {
                continue;
            }
            if let Some((_, rest)) = line.split_once("tag = \"")
                && let Some((tag, _)) = rest.split_once('"')
            {
                keys.push(("serde tag".to_owned(), tag.to_owned()));
            }
            if depth == 0 {
                if let Some((keyword, name)) = type_declaration(line)
                    && line.ends_with('{')
                {
                    owner = name.to_owned();
                    is_enum = keyword == "enum";
                    depth = 1;
                }
                continue;
            }
            if depth == 1 && is_enum {
                let name = leading_ident(line);
                if name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    variant = name.to_owned();
                    keys.push((owner.clone(), snake(name)));
                    if let (Some(open), Some(close)) = (line.find('{'), line.rfind('}')) {
                        for field in line[open + 1..close].split(',') {
                            if let Some(field) = field_name(field) {
                                keys.push((format!("{owner}::{variant}"), field.to_owned()));
                            }
                        }
                    }
                }
            } else if let Some(field) = field_name(line) {
                let within = if is_enum {
                    format!("{owner}::{variant}")
                } else {
                    owner.clone()
                };
                keys.push((within, field.to_owned()));
            }
            depth += line.matches('{').count();
            depth = depth.saturating_sub(line.matches('}').count());
        }
        keys
    }

    // No report key is a ratio, and none names a source-payload figure: the
    // snapshot's types state physical bytes, each beside its source and
    // scope. A scan of every snapshot type's source, enum variants and serde
    // tags included, matched by part as the reducer's scan matches. The
    // streaming window events wrap these types in the engine crate, which
    // this crate cannot read; their own scan walks the events' serialized
    // keys with the same matcher.
    #[test]
    fn no_report_field_pairs_source_and_physical() {
        let sources = [
            ("snapshot.rs", include_str!("snapshot.rs")),
            ("pool.rs", include_str!("pool.rs")),
            ("total.rs", include_str!("total.rs")),
            ("host.rs", include_str!("host.rs")),
            ("ledger.rs", include_str!("ledger.rs")),
            ("ledger/entry.rs", include_str!("ledger/entry.rs")),
            ("ledger/snapshot.rs", include_str!("ledger/snapshot.rs")),
            ("ledger/summary.rs", include_str!("ledger/summary.rs")),
            ("peaks.rs", include_str!("peaks.rs")),
            ("row.rs", include_str!("row.rs")),
        ];
        let mut all = Vec::new();
        for (file, source) in sources {
            for (owner, key) in report_keys(source) {
                for word in SOURCE_FIGURE_FIELD_WORDS.iter().chain(&RATIO_FIELD_WORDS) {
                    assert!(
                        !field_names_word(&key, word),
                        "{file}: {owner}.{key} names `{word}`"
                    );
                }
                all.push((owner, key));
            }
        }
        assert!(
            all.len() > 80,
            "the scan read the snapshot's keys: {}",
            all.len()
        );
        let has = |owner: &str, key: &str| all.iter().any(|(o, k)| o == owner && k == key);
        // Struct fields, inline and multi-line variant fields, variant names
        // and serde tags all reach the scan.
        assert!(has("PoolRow", "live_bytes"));
        assert!(has("LayerRoom", "band_headroom_bytes"));
        assert!(has("Pool", "high_water_since"));
        assert!(has("PoolId::ShSparse", "section"));
        assert!(has("Amount::Unavailable", "reason"));
        assert!(has("Source::OsProcess", "measure"));
        assert!(has("SwapchainRow::Derived", "image_count_assumed"));
        assert!(has("SwapchainRow::Absent", "reason"));
        assert!(has("GapTreatment::InUnattributed", "why"));
        assert!(has("HighWaterSince::WindowTake", "takes"));
        assert!(has("Amount", "unavailable"));
        for tag in ["kind", "layout", "state", "treatment", "since"] {
            assert!(has("serde tag", tag), "serde tag `{tag}`");
        }
    }
}
