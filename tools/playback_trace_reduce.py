#!/usr/bin/env python3
"""Join a camera-route playback record with a Metal System Trace export, or,
in `memory` mode, summarize what used memory over the run (see Memory mode),
or, in `stages` mode, report each CPU stage's worst frame (see Stages mode).

A playback run (`--camera-route`) writes a per-frame record (schema v2; v1
reads the same) and wraps each frame's drain and frame encoders in a
`pr-frame <k> <site>` debug group, where k is the record row's
`frame` and the site is `lightmap`, `sh`, `probe` or `frame`. The `probe` site
marks a landed reflection-probe batch; its encoders are counted, and its GPU
time is the record's `probe_writes_us`, not a drain below. The `sh` site also
marks the SH and mover-channel pool growth copies and carries the mover
depth-tile flushes made at the SH drain, so all of them count as SH drain GPU
time. Marks from before the site was added read `pr-frame <k>`. This reducer
joins the record with an `xctrace export` of the run's `metal-application-intervals` and
`metal-gpu-intervals` tables, and reports per frame and per run. See
`context/lib/rendering_pipeline.md` §12 (GPU Pass Timing: Without timestamp
support, Pin the GPU clock).

The join
--------
* In `metal-application-intervals`, a marked encoder row is a child of a
  command buffer row (encoder id all ones) with the same command buffer id,
  and its label carries the mark. A mark on the command buffer row's own
  label names no encoder, so it joins no GPU row: it counts toward the
  frame's coverage and its frame encoder, never toward its drains. xctrace's
  own "Frame N" is never k.
* Only "Encoding" rows (creation to commit, on the main thread) are command
  buffer rows, when the export has an event-type column. The start bounds
  below assume a command buffer row lies inside its frame's CPU work; a row of
  another event type could run past the next frame's start.
* A mark's site says what it marks. A mark with no site is classified by its
  command buffer's label: "Streamed Lightmap Drain", "Streamed SH Upload
  Copies", "Streamed Probe Installs" or "Frame Encoder". wgpu's Metal backend
  relabels the last command buffer of every queue submit "(wgpu internal)
  Signal", so an older mark on such a buffer cannot be classified. The site
  wins over any label. A site the reducer does not know is its own kind,
  counted per run: never a drain, and it never makes a drain read `missing`.
* `metal-gpu-intervals` rows (any channel: SDMA0, GFX, ...) join a drain by
  the marked encoder's command buffer id, so every encoder of a drain command
  buffer counts: a mark covers only one encoder, and wgpu may split a drain's
  buffer into several (a texture-init clear before a partial copy, a timestamp
  write). A drain command buffer holds only that drain's work; the per-frame
  upload copies submitted with it are a separate buffer. Every other mark,
  the frame encoder's and an unattributed one's, joins its own encoder by
  encoder id: a frame encoder's buffer also holds the frame's unmarked render
  passes, and an unattributed mark's buffer may be that one.
* Attribution is by mark only, never by time overlap: a drain recorded on
  frame k is frame k's, however late the GPU runs it, including after frame
  k + 1's work begins.
* A frame's GPU time per resource is the union of all its matched GPU
  intervals across channels and encoders, so nested and coalesced rows count
  once (§12). The drain total is the union of the lightmap and SH intervals.

Matched frames
--------------
Frame k's encoding is covered when k is the record's first row, or the
trace holds frame k - 1's frame encoder mark, or row k - 1 is a no-draw row
(which encodes no frame encoder) whose own encoding is covered. A frame's
drains are encoded after frame k - 1's frame encoder, so a covered frame's
drains are all in the trace; the first marked frame of a trace attached
mid-run, and any frame after a stretch of missing rows, is not covered. A
hold or route frame is matched when it is covered and the trace holds its own
frame encoder mark. A no-draw frame is matched when it is covered and the
trace marks some later frame, so it did not end before the frame's drains.
Unmatched frames leave every per-run figure and are counted and named; an
unmatched frame never counts as zero drain GPU time. Hold frames before the
trace attached are not an error. A record with no matched frame at all is an
error (exit 2), and so is a malformed record.

Within a matched frame, a resource's drain GPU time reads `missing`, not
zero, when one of its marked command buffers has no GPU row (the trace ended
before the GPU ran it) or when the record says the frame landed work for that
resource (lightmap pairs installed, repack copies or growth layers copied; SH
slices landed) but the trace holds no encoder for it. Items admitted on frame
k are submitted on k + 1 or later, so admission alone never expects an
encoder; a record without the landed fields falls back to its admitted items.
Such frames leave the drain statistics and are counted.

Unattributed work. An older mark that no label classifies is marked GPU work
of frame k that may be either drain, so it makes the frame's lightmap, SH and
total drain read `missing` with the reason "marked GPU work on a relabelled
command buffer could not be attributed". Adding it to one resource, or
leaving it out, would report a partial number as the whole drain. The work
itself, the union of its GPU intervals, is reported per frame
(`unattributed`) and per run. Current marks name their site, so a current
trace has none.

Per-run figures
---------------
Interval p50, p95, max (nearest rank) and frames over budget cover matched
route rows only, and leave out rows carrying a change mark or a gap. The
`route_record_wide` row gives the same figures over every unmarked route row
in the record, matched or not: it reads only the record, never the trace.
Hold, no-draw and marked rows are reported apart with their own counts. Drain
GPU statistics cover matched, unmarked route frames; warm, cold and
pool-growth drains are counted and summarized apart. A record from before the
drain, cold and growth columns existed has no drain flags or marks: flags read
`unknown`, never false, and the output says the marks were not recorded.

Over-budget charge (both readings)
----------------------------------
A row's `interval_us` runs from the previous world frame's start to its own
frame's start, so row k's interval is the time frame k - 1 took. Frame k's own
drains are encoded after frame k starts, so they cannot have stretched it.
For a measured route frame k whose interval exceeds the budget:

* own: the drain GPU time of the drains marked k - 1, the frame whose start
  opens the interval, whatever its phase. It reads `missing` when frame
  k - 1's drain is missing, or frame k - 1 has no record row or is unmatched.
  A frame with no drain reads 0.
* own + in flight: own, plus the whole drain GPU time of every earlier frame
  j < k - 1 whose drain was still on the GPU when frame k - 1 began.

The trace holds no frame-start event, and no mark sits at a fixed lag from
one: the CPU work before the first mark (ticks, the streaming step, the SH
residency drain, eye and visibility work, and before the frame encoder, the
surface acquire, which blocks under vsync) varies frame to frame by several
ms. So S(k - 1), frame k - 1's start, is bounded rather than estimated. Every
marked row of frame j, and its command buffer row (encoding, creation to
commit, on the main thread), falls after S(j) and before S(j + 1). With
earliest(j) and latest(j) the first start and last end of those rows:

    U = min(earliest(k - 1), earliest(k) - interval_k)
    L = max(latest(k - 2), latest(k - 1) - interval_k - 1 µs)

(the record truncates the interval to the microsecond). An earlier frame's
drain whose GPU end is at or before L was done when frame k - 1 began; one
that ends after U was in flight; one that ends in (L, U] may have been.

The in-flight reading never adds a partial number. It reads `missing`, and
names each cause, when an earlier drain:

* may have been in flight (its end lies in (L, U]);
* was in flight but its GPU time is unknown: its frame is unmatched, has no
  record row, or holds unattributed work;
* has an unknown end: a command buffer with no GPU row, or landed work
  with no encoder, on any record frame inside the trace's marked span, matched
  or not. Such a drain may be in flight for every later window, so one
  dropped row can blank a long run; the per-run block counts the rows each
  cause blanked.

It also reads `missing` when S(k - 1) may precede the first marked row of the
covered stretch that ends at frame k - 1, since a frame before that stretch
may hold drains the trace never saw. A drain encoded before the stretch and
still running after S(k - 1) is the one case it cannot see. The per-run
counts take known drains only: a possible in-flight drain is counted apart.

GPU clock
---------
Every GPU figure names the clock it ran at. With `--ioreg <log>` (a poll
loop printing a timestamp line, then `"Core Clock(MHz)"=<n>` and friends, as
`docs/camera-routes.md` §"GPU time on a Mac" gives), polls join the trace by
wall time: the export's table of contents (`--toc`, or a `<trace-toc>` file in
the trace dir) gives the trace's start date, so trace time t maps to start +
t. The clock is the median, min and max of every non-zero `Core Clock(MHz)`
reading in polls inside the matched route frames' trace span. A poll log with
whole-second stamps (e.g. `date +%s`) widens the span by one second at its
start. A zero or missing reading is unrecorded. With no table of contents, or
a start date that does not parse, the time bases cannot be aligned: the
reducer says why and reports the clock over the whole poll log, labelled as
such. Without `--ioreg` the clock reads unrecorded: the engine records none
in-process (`gpu_clock: unrecorded`). An unrecorded clock never reads as
pinned.

Output
------
Text by default, or the whole summary with `--json`. `--budget-ms` sets the
frame-interval budget (default 16.667 ms, one 60 Hz frame). By default the
over-budget table lists only rows with a drain charged or a reading missing,
and the per-frame table only frames with a drain, or over budget with one in
flight; `--all-frames` lists every one.

Memory mode
-----------
`memory` needs no trace. It summarizes what used GPU and host memory over one
run from its memory window snapshots (`rendering_pipeline.md` §12, Memory
Accounting): per family p50 at window close and peak since the previous close,
per pool capacity, live, high-water and slack in the pool's own physical
bytes, host rows, and `unattributed`, device and host. It writes
`postretro.memory_summary.v1`, text by default or JSON with `--json`.

* Which run. `--run` names the telemetry run. The record at `--record` is read
  only when its header's `telemetry_run` is that run: a complete one is the
  summary's source, an aborted one is refused naming its reason, and a record
  of any schema but `postretro.camera_route_playback.v2` is an error. With no
  record of that run at the path, the run never published one: its own
  `playback_memory_window` events in `--events` are read alone and the
  summary is partial. A run whose events hold no memory window (it ended
  before its first window closed) is an error, never an empty summary.
* Apart from the route. The span before the first row (load and Settling) is
  named and never a route peak. Windows holding no route row, and every window
  from the first mid-run change on (a change-marked row, or a pawn life-state
  change or teleport its event names), are reported apart with their counts.
  A gap sets nothing apart. From events alone, a `playback_window` counts
  marked route rows without telling a change from a gap. A change marks every
  later row, so marks followed by an unmarked route row in a later window
  were gaps: that window stays, named. Marks no unmarked row follows set every
  window from there apart, as a change would. A repeated memory window or
  `playback_window` of one span is left out, the first kept, and counted.
* Samples. `--samples` is the measuring verb's JSONL: a `{"kind": "samples",
  "schema": "postretro.memory_samples.v1"}` line, one `{"kind": "series",
  "series", "source": {"kind": "os_process", "measure"}, "extent": "process" |
  "system_wide", "platform", "cadence_ms", "feeds_host_unattributed",
  "includes"}` line per series, `{"kind": "sample", "series", "unix_ms",
  "query_ms", "bytes"}` points (or `"unavailable": reason`), and an optional
  `{"kind": "process_end", "unix_ms"}`. A series is declared once.
  `feeds_host_unattributed` (default true; never true for a system-wide
  series) says whether host `unattributed` reads the series: false for a
  figure holding memory that is not the host's, such as Windows private
  bytes, which hold the driver's commit for GPU allocations. `includes`
  (optional) says in plain words what the figure holds, printed beside it.
  `query_ms` (optional) is `[start, end]`, the OS query that took the reading,
  on the `unix_ms` clock; `unix_ms` is its middle. Host `unattributed` is a
  feeding series' total less every host row, each snapshot paired by wall
  clock with that series' nearest sample. A sample pairs only when its whole
  query lies within one cadence of the snapshot (its `unix_ms`, for a point
  without `query_ms`); a farther one leaves the snapshot unavailable, naming
  the gap. A run read from its events (killed, or ended without publishing
  its record) has its time from its last memory window to its end covered by
  the samples alone, labelled; the end is its `run_end` event's time when it
  wrote one, else the kill.
* Statements. Every host figure names the engine's build profile, and a
  debug-assertion engine's summary says its host figures are not a release
  engine's. Route peaks are lower bounds on the map's worst camera cell. The
  route's ledger peak is set beside the 2 GB target (read as 2 GiB) as a fact,
  never a failure. Unavailable figures keep their reason; none reads 0.

A refused or unreadable input exits 2; any summary, partial included, exits 0.

Stages mode
-----------
`stages` reads one `postretro.camera_route_playback.v2` record alone, no trace
and no telemetry, and writes `postretro.playback_stages.v1`, text by default or
JSON with `--json`. Figures cover unmarked route rows: route phase, no change
mark, no gap.

* Charging. Row k's `interval_us` is frame k - 1's time; row k's `cpu_ns` and
  `drain` are frame k's own. A frame's worst-stage entry names the row after
  it as its interval row; a worst-interval entry names the frame before it as
  the charged frame.
* Window close. A row whose frame is a positive multiple of 120 carries the
  playback window's close (log lines, telemetry, memory snapshot) in its
  interval, unmarked. Such rows are flagged, and every figure is also given
  without them: interval median, p99 and max, each stage's worst frame (left
  out when its interval row is a window close), and the worst rows.
* Per stage: every `cpu_ns` column the rows carry, the frames it ran on, its
  worst frame, that frame's interval row and interval, and its drain facts:
  admitted items and bytes per resource; each pool's repack kind and the
  copies recorded that frame (a spread repack's later slices read `slice`); a
  compaction that found no copy order; growth, and the layers copied and
  zeroed; cold staging; and the lightmap hold: held, plan in flight, the
  drains a landed plan took, the post-hold delta and the uncharged bytes the
  first batch after a hold carried; and the SH drain's evicted, installed,
  released, staged and copied counts with its phase times, and its write
  stream: slices landed, batches built and their build time, carried
  departures, clusters waiting with the longest wait, bytes in hand and
  whether a batch was out. A drain field the
  record lacks reads `?` in text and `null` in JSON, never zero.
* SH phases: `render_sh_drain`'s worst frame, and its worst without
  window-close rows, by phase, with `unattributed` the drain's time outside
  every phase. Over the run, each phase's median and worst over the drains
  that ran it, its time per installed MiB over install drains, and the phase
  that dominates install drains and eviction drains (evicted, installed
  nothing).
* SH write stream: the in-hand peak; the longest stream wait in drains, over
  all and for mandatory clusters; carried departures; the slowest and the
  largest landing (drains from placement), and landings of clusters of 4 MiB
  or more; the stream thread's build time per landed MiB with the staging it
  created. With CPU timing: frames whose `render_sh_drain` passed SH's 1 ms
  share, the worst `render_sh_drain` that admitted no SH cluster, and `work`
  less the streaming drains, and each other stage, median and p99 on frames
  the stream thread built during (`sh_stream_busy_ns` above zero) against
  frames it idled, window-close rows left out. A record from before the
  stream's fields reads it unavailable.
* Summed worst frames: by `lightmap_drain` + `probe_drain` + `render_sh_drain`
  CPU time, and by `gpu.lightmap_drain_us` + `gpu.probe_writes_us` +
  `gpu.sh_upload_us` when rows carry GPU times; a drain that did not run, or
  whose column the record predates, adds nothing to its frame's sum.
* Streaming steps: the lightmap drain's bounded steps (`lightmap_steps_ns`),
  its time outside them, by phase and on the five frames with the most
  (`unphased` is what no phase timed), the target units its drains applied,
  the drains a count stopped each step in with work left, SH's included, pairs
  and probes installed, and late block-frames.
* Absent is not zero. With CPU timing off the stages read unavailable with the
  header's reason; a column that ran on no unmarked route frame says so.
* The ten worst intervals, each with its charged frame's CPU split and drain
  facts.

Standard library only. Usage:

    python3 tools/playback_trace_reduce.py --record <playback.json> \
        --trace-dir <dir of exported tables, .xml or .xml.xz> \
        [--toc <toc.xml>] [--ioreg <ioreg log>] [--budget-ms 16.667] \
        [--all-frames] [--json]
    python3 tools/playback_trace_reduce.py memory --record <playback.json> \
        --events <telemetry.jsonl> --run <run id> [--samples <samples.jsonl>] [--json]
    python3 tools/playback_trace_reduce.py stages --record <playback.json> [--json]
"""

import argparse
import json
import lzma
import sys
import xml.etree.ElementTree as ET
from pathlib import Path

# The reducer's modules sit in `playback_reduce/` beside this script.
sys.path.insert(0, str(Path(__file__).resolve().parent))

# Every module's names stay reachable from this one, as before the split.
from playback_reduce.common import *  # noqa: E402,F401,F403
from playback_reduce.trace_input import *  # noqa: E402,F401,F403
from playback_reduce.record import *  # noqa: E402,F401,F403
from playback_reduce.join import *  # noqa: E402,F401,F403
from playback_reduce.clock import *  # noqa: E402,F401,F403
from playback_reduce.render import *  # noqa: E402,F401,F403
from playback_reduce.common import (  # noqa: E402
    APP_SCHEMA, DEFAULT_BUDGET_MS, GPU_SCHEMA, ReduceError,
)
from playback_reduce.clock import clock_summary, parse_ioreg, route_span_ns  # noqa: E402
from playback_reduce.join import reduce_run  # noqa: E402
from playback_reduce.memory_render import memory_main, reduce_memory  # noqa: E402,F401
from playback_reduce.render import render_text  # noqa: E402
from playback_reduce.stages_render import reduce_stages, stages_main  # noqa: E402,F401
from playback_reduce.trace_input import find_exports, read_toc_start, read_trace  # noqa: E402


# ---------------------------------------------------------------- driver


def reduce_paths(record_path, trace_dir, ioreg_path=None, toc_path=None,
                 budget_ms=DEFAULT_BUDGET_MS):
    with Path(record_path).open(encoding="utf-8") as handle:
        record = json.load(handle)
    exports = find_exports(trace_dir)
    for schema in (APP_SCHEMA, GPU_SCHEMA):
        if schema not in exports:
            raise ReduceError(f"{trace_dir} holds no `{schema}` export")
    marks, gpu = read_trace(exports[APP_SCHEMA], exports[GPU_SCHEMA])
    summary = reduce_run(record, marks, gpu, budget_ms)
    summary["record"]["path"] = str(record_path)
    summary["trace"]["dir"] = str(trace_dir)
    if ioreg_path is not None:
        with Path(ioreg_path).open(encoding="utf-8", errors="replace") as handle:
            polls = parse_ioreg(handle.read())
        toc = toc_path or exports.get("toc")
        if toc is None:
            start, why = None, "no trace table of contents (--toc, or a <trace-toc> file)"
        else:
            start, why = read_toc_start(toc)
        span = route_span_ns(summary, gpu, marks)
        if start is not None and span is None:
            why = "no matched route frame to place"
        if why is not None:
            clock = clock_summary(polls, None,
                                  scope=f"the whole poll log (time bases not aligned: {why})")
        else:
            clock = clock_summary(polls, (start + span[0] / 1e9, start + span[1] / 1e9))
        summary["gpu_clock"] = clock
    return summary


def main(argv=None):
    argv = sys.argv[1:] if argv is None else list(argv)
    if argv[:1] == ["memory"]:
        return memory_main(argv[1:])
    if argv[:1] == ["stages"]:
        return stages_main(argv[1:])
    parser = argparse.ArgumentParser(
        description="Join a camera-route playback record with a Metal System Trace export.")
    parser.add_argument("--record", type=Path, required=True, help="playback record JSON")
    parser.add_argument("--trace-dir", type=Path, required=True,
                        help="directory of `xctrace export` tables (.xml or .xml.xz)")
    parser.add_argument("--toc", type=Path, help="the export's table of contents "
                        "(default: a <trace-toc> file in --trace-dir)")
    parser.add_argument("--ioreg", type=Path, help="ioreg PerformanceStatistics poll log")
    parser.add_argument("--budget-ms", type=float, default=DEFAULT_BUDGET_MS,
                        help="frame interval budget in ms (default 16.667)")
    parser.add_argument("--all-frames", action="store_true",
                        help="list every matched frame, not only drain and over-budget ones")
    parser.add_argument("--json", action="store_true", help="print the summary as JSON")
    args = parser.parse_args(argv)
    try:
        summary = reduce_paths(args.record, args.trace_dir, args.ioreg, args.toc, args.budget_ms)
    # A truncated .xz raises EOFError; a corrupt one, LZMAError.
    except (ReduceError, OSError, ValueError, EOFError, ET.ParseError, lzma.LZMAError) as err:
        print(f"playback_trace_reduce: error: {err}", file=sys.stderr)
        return 2
    if args.json:
        json.dump(summary, sys.stdout, indent=2)
        sys.stdout.write("\n")
    else:
        sys.stdout.write(render_text(summary, args.all_frames))
    return 0


if __name__ == "__main__":
    sys.exit(main())
