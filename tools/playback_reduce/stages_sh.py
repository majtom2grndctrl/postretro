"""Stages mode's SH drain view: each frame's SH drain facts and phase times,
the worst frames by both streaming drains summed, the SH phase summary over
the run, and the write stream's figures: waits, bytes in hand, landings, the
stream thread's build cost, frames over SH's CPU share, and the frame
thread's other stages while the stream thread builds against while it idles."""

from .common import is_int, nearest_rank

# The SH drain's counted facts, `drain.sh_<name>` on a row. The write
# stream's: slices landed, batches landed and their build time, the stream
# thread's busy time and the staging it created over the frame's interval,
# and the controller's view after the drain (carried departures, clusters in
# the stream wait and the longest waits in drains, bytes in hand, and the
# largest cluster installed with the drains it took to land); and the
# waiting budget the drain ran under (its time budget and landing bound).
SH_FACTS = ("evicted_clusters", "released_words", "released_rows", "staged_bytes",
            "copy_commands", "placed_clusters", "placed_bytes", "installed_clusters",
            "installed_bytes", "slices_landed", "stream_batches", "stream_build_ns",
            "stream_busy_ns", "stream_staging_created", "carried_clusters",
            "waiting_clusters", "longest_wait_drains", "longest_mandatory_wait_drains",
            "longest_wait_while_mandatory_drains", "in_hand_bytes", "largest_landed_bytes", "largest_landed_drains", "budget_ns",
            "landing_bound_bytes")
# Flags, `drain.sh_<name>`: a request was out after the drain; the budget was
# raised above its base.
SH_FLAGS = ("batch_out", "budget_raised")
MIB = 1 << 20
# SH's share of a frame's CPU on the frame thread (the owner's split with the
# lightmap drain, `streaming-frame-bounds--sh-pool`).
SH_CPU_SHARE_NS = 1_000_000
# A cluster at least this large counts as large for landing times: half the
# default 8 MiB play drain cap.
LARGE_CLUSTER_BYTES = 4 * MIB
# CPU columns that are not one stage of the frame thread's work.
NOT_A_STAGE = frozenset({"total", "work", "wait", "wait_acquire", "wait_present",
                         "unattributed"})
DRAIN_STAGES = ("lightmap_drain", "render_sh_drain")


def sh_facts(row):
    """A frame's SH drain facts from its own row. A field the record lacks
    reads None. `phases_ns` is None with CPU timing off, on a frame whose
    drain stage did not run, and where SH does not stream; `unattributed_ns`
    is `render_sh_drain` less every phase, the time outside the meter."""
    drain = row.get("drain") or {}
    out = {name: drain.get(f"sh_{name}") for name in SH_FACTS + SH_FLAGS}
    phases = drain.get("sh_phases_ns")
    out["phases_ns"] = phases if isinstance(phases, dict) else None
    drain_ns = (row.get("cpu_ns") or {}).get("render_sh_drain")
    out["unattributed_ns"] = (None if out["phases_ns"] is None or drain_ns is None
                              else drain_ns - sum(out["phases_ns"].values()))
    return out


def validate_sh(row, where, error):
    drain = row.get("drain") or {}
    for name in SH_FACTS:
        value = drain.get(f"sh_{name}")
        if value is not None and not is_int(value):
            raise error(f"{where}: `drain.sh_{name}` is not an integer")
    for name in SH_FLAGS:
        value = drain.get(f"sh_{name}")
        if value is not None and not isinstance(value, bool):
            raise error(f"{where}: `drain.sh_{name}` is not a boolean")
    phases = drain.get("sh_phases_ns")
    if phases is None:
        return
    if not isinstance(phases, dict):
        raise error(f"{where}: `drain.sh_phases_ns` is not an object")
    for label, value in phases.items():
        if not is_int(value):
            raise error(f"{where}: `drain.sh_phases_ns.{label}` is not an integer")


# ---------------------------------------------------------------- summed worst


def cpu_sum(row):
    cpu = row.get("cpu_ns") or {}
    lightmap, sh = cpu.get("lightmap_drain"), cpu.get("render_sh_drain")
    if lightmap is None and sh is None:
        return None
    return {"sum": (lightmap or 0) + (sh or 0), "lightmap": lightmap, "sh": sh}


def gpu_sum(row):
    gpu = row.get("gpu") or {}
    lightmap, sh = gpu.get("lightmap_drain_us"), gpu.get("sh_upload_us")
    if lightmap is None and sh is None:
        return None
    return {"sum": (lightmap or 0) + (sh or 0), "lightmap": lightmap, "sh": sh}


def summed_worst(rows, of, interval_of, drain_facts, by_frame):
    """The frame among `rows` whose two drains sum largest under `of`, earliest
    on a tie, with its interval and drain facts. A drain that did not run adds
    nothing to its frame's sum."""
    best = None
    for row in rows:
        figures = of(row)
        if figures is not None and (best is None or figures["sum"] > best[1]["sum"]):
            best = (row, figures)
    if best is None:
        return None
    row, figures = best
    entry = {"frame": row["frame"], "sum": figures["sum"], "lightmap": figures["lightmap"],
             "sh": figures["sh"]}
    entry.update(interval_of(row["frame"], by_frame))
    entry["drain"] = drain_facts(row)
    return entry


def summed_worst_frames(route, kept, cpu_on, by_frame, interval_of, drain_facts):
    """Worst by `lightmap_drain` + `render_sh_drain` CPU (ns), and by the
    lightmap drain's and SH upload's GPU spans (µs), each with and without
    frames whose interval row closes a playback window."""
    def both(of):
        return {"worst": summed_worst(route, of, interval_of, drain_facts, by_frame),
                "worst_without_window_close":
                    summed_worst(kept, of, interval_of, drain_facts, by_frame)}
    cpu = both(cpu_sum) if cpu_on else None
    gpu = both(gpu_sum)
    return {
        "cpu_ns": cpu,
        "cpu_unavailable": None if cpu_on else "CPU timing was off",
        "gpu_us": gpu if gpu["worst"] is not None else None,
        "gpu_unavailable": None if gpu["worst"] is not None else
            "no unmarked route row carries a GPU span for either drain",
    }


# ---------------------------------------------------------------- phase summary


def phase_labels(drains):
    labels = {}
    for row in drains:
        for label in row["drain"]["sh_phases_ns"]:
            labels.setdefault(label, None)
    return list(labels)


def dominant(drains, labels):
    """The phase with the most time summed over `drains`, its share of their
    summed phases, and the drain count; None with no drain."""
    if not drains:
        return {"drains": 0, "phase": None, "share": None}
    totals = {label: sum(row["drain"]["sh_phases_ns"].get(label, 0) for row in drains)
              for label in labels}
    whole = sum(totals.values())
    phase = max(labels, key=lambda label: (totals[label], -labels.index(label)))
    return {"drains": len(drains), "phase": phase,
            "share": None if whole == 0 else totals[phase] / whole}


def placed(drain, unit):
    """A drain's placed clusters or bytes. A record from before placing and
    installing were apart has no placed fields; its installs were placed in
    the same drain."""
    value = drain.get(f"sh_placed_{unit}")
    return drain.get(f"sh_installed_{unit}") if value is None else value


def phase_summary(route):
    """Each SH phase's median and worst over the unmarked route drains that
    ran it, its time per placed MiB over placement drains, and the phase that
    dominates install drains and eviction drains (evicted, placed nothing).
    Install drains are those that completed a placement. A placement spans
    drains under the drain limits, so placement drains are every drain that
    ran `install_placement` or placed: charged to install drains alone, a
    phase's time per MiB leaves out the drains its placements began in (the
    build runs on the stream thread). Unattributed is `render_sh_drain` less
    every phase."""
    drains = [row for row in route
              if isinstance((row.get("drain") or {}).get("sh_phases_ns"), dict)]
    if not drains:
        return None
    labels = phase_labels(drains)
    installs = [row for row in drains if (placed(row["drain"], "bytes") or 0) > 0]
    placing = [row for row in drains if (placed(row["drain"], "bytes") or 0) > 0
               or row["drain"]["sh_phases_ns"].get("install_placement")]
    evictions = [row for row in drains if (row["drain"].get("sh_evicted_clusters") or 0) > 0
                 and not (placed(row["drain"], "clusters") or 0)]
    placed_mib = sum(placed(row["drain"], "bytes") for row in installs) / MIB
    phases = []
    for label in labels:
        values = [row["drain"]["sh_phases_ns"].get(label) for row in drains]
        ran = [value for value in values if value]
        on_placing = sum(row["drain"]["sh_phases_ns"].get(label, 0) for row in placing)
        phases.append({
            "phase": label, "ran": len(ran),
            "median_ns": nearest_rank(ran, 50), "max_ns": max(ran) if ran else None,
            "ns_per_placed_mib": on_placing / placed_mib if placed_mib else None,
        })
    rest = [sh_facts(row)["unattributed_ns"] for row in drains]
    rest = [value for value in rest if value is not None]
    return {
        "drains": len(drains),
        "install_drains": len(installs),
        "placement_drains": len(placing),
        "placed_mib": placed_mib,
        "phases": phases,
        "unattributed": {"n": len(rest), "median_ns": nearest_rank(rest, 50),
                         "max_ns": max(rest) if rest else None},
        "dominant": {"install_drains": dominant(installs, labels),
                     "eviction_drains": dominant(evictions, labels)},
    }


# ---------------------------------------------------------------- write stream


def sh_value(row, name):
    return (row.get("drain") or {}).get(f"sh_{name}")


def cpu_value(row, label):
    return (row.get("cpu_ns") or {}).get(label)


def peak(rows, name):
    """The row with the largest `drain.sh_<name>`, earliest on a tie, as
    {value, frame}; None when no row carries it."""
    best = None
    for row in rows:
        value = sh_value(row, name)
        if value is not None and (best is None or value > best["value"]):
            best = {"value": value, "frame": row["frame"]}
    return best


def landing_summary(route):
    """Each drain's largest installed cluster and the drains from its
    placement to its landing: the slowest landing, and the landings of large
    clusters (`LARGE_CLUSTER_BYTES` or more)."""
    landed = [row for row in route if (sh_value(row, "largest_landed_bytes") or 0) > 0]
    if not landed:
        return None

    def entry(row):
        return {"frame": row["frame"], "bytes": sh_value(row, "largest_landed_bytes"),
                "drains": sh_value(row, "largest_landed_drains")}
    slowest = max(landed, key=lambda row: (sh_value(row, "largest_landed_drains") or 0,
                                           -row["frame"]))
    largest = max(landed, key=lambda row: (sh_value(row, "largest_landed_bytes"),
                                           -row["frame"]))
    large = [sh_value(row, "largest_landed_drains") for row in landed
             if sh_value(row, "largest_landed_bytes") >= LARGE_CLUSTER_BYTES]
    large = [value for value in large if value is not None]
    return {"landings": len(landed), "slowest": entry(slowest), "largest": entry(largest),
            "large_min_bytes": LARGE_CLUSTER_BYTES,
            "large": {"n": len(large), "median_drains": nearest_rank(large, 50),
                      "max_drains": max(large) if large else None}}


def build_summary(route):
    """The stream thread's build time per landed MiB, with the batches and the
    staging buffers it created. Build time and staged bytes both count in the
    drain a batch's last slice lands."""
    carried = [row for row in route if sh_value(row, "stream_batches") is not None]
    if not carried:
        return None
    batches = sum(sh_value(row, "stream_batches") for row in carried)
    build_ns = sum(sh_value(row, "stream_build_ns") or 0 for row in carried)
    staged = sum(sh_value(row, "staged_bytes") or 0 for row in carried
                 if sh_value(row, "stream_batches"))
    created = [row for row in carried if sh_value(row, "stream_staging_created")]
    return {"batches": batches, "build_ns": build_ns, "staged_bytes": staged,
            "build_ns_per_mib": build_ns / (staged / MIB) if staged else None,
            "staging_created": sum(sh_value(row, "stream_staging_created") for row in created),
            "staging_created_frames": [row["frame"] for row in created]}


def over_share(route):
    """Frames whose `render_sh_drain` passed SH's CPU share, with the worst."""
    timed = [row for row in route if cpu_value(row, "render_sh_drain") is not None]
    over = [row for row in timed if cpu_value(row, "render_sh_drain") > SH_CPU_SHARE_NS]
    worst = max(over, key=lambda row: (cpu_value(row, "render_sh_drain"), -row["frame"]),
                default=None)
    return {"share_ns": SH_CPU_SHARE_NS, "timed": len(timed), "over": len(over),
            "worst": None if worst is None else
                {"frame": worst["frame"], "ns": cpu_value(worst, "render_sh_drain")}}


def worst_admitting_nothing(route):
    """The slowest `render_sh_drain` on a frame whose drain admitted no SH
    cluster: its cost is evictions, landings and bookkeeping alone."""
    idle = [row for row in route if cpu_value(row, "render_sh_drain") is not None
            and (row.get("drain") or {}).get("sh_admitted_items") == 0]
    worst = max(idle, key=lambda row: (cpu_value(row, "render_sh_drain"), -row["frame"]),
                default=None)
    if worst is None:
        return None
    return {"frame": worst["frame"], "ns": cpu_value(worst, "render_sh_drain"),
            "sh": sh_facts(worst)}


def outside_drains(row):
    """`work` less both streaming drains: the frame thread's other stages."""
    work = cpu_value(row, "work")
    if work is None:
        return None
    return work - sum(cpu_value(row, label) or 0 for label in DRAIN_STAGES)


def spread(values):
    values = [value for value in values if value is not None]
    return {"n": len(values), "median_ns": nearest_rank(values, 50),
            "p99_ns": nearest_rank(values, 99)}


def contention(kept):
    """The frame thread's stages outside the streaming drains on frames the
    stream thread built during (`sh_stream_busy_ns` above zero) against frames
    it idled, over frames whose interval row closes no playback window."""
    rows = [row for row in kept if sh_value(row, "stream_busy_ns") is not None
            and row.get("cpu_ns")]
    if not rows:
        return None
    groups = {"building": [row for row in rows if sh_value(row, "stream_busy_ns") > 0],
              "idle": [row for row in rows if sh_value(row, "stream_busy_ns") == 0]}
    labels = []
    for row in rows:
        for label in row["cpu_ns"]:
            if label not in labels and label not in NOT_A_STAGE and label not in DRAIN_STAGES:
                labels.append(label)
    out = {}
    for name, members in groups.items():
        busy = [sh_value(row, "stream_busy_ns") for row in members]
        out[name] = {
            "frames": len(members),
            "busy_ns": spread(busy) if name == "building" else None,
            "outside_drains": spread([outside_drains(row) for row in members]),
            "stages": {label: spread([cpu_value(row, label) for row in members])
                       for label in labels},
        }
    return out


def stream_summary(route, kept, cpu_on):
    """The write stream over unmarked route rows: the in-hand peak, the longest
    waits in drains, landings, the build cost per MiB, and, with CPU timing,
    frames over SH's share, the worst frame that admitted nothing and the
    stages outside the drains while the stream thread builds or idles. None
    for a record from before the stream's row fields."""
    if not any(sh_value(row, name) is not None for row in route
               for name in ("in_hand_bytes", "stream_busy_ns")):
        return None
    return {
        "in_hand_peak": peak(route, "in_hand_bytes"),
        "longest_wait": peak(route, "longest_wait_drains"),
        "longest_mandatory_wait": peak(route, "longest_mandatory_wait_drains"),
        "carried_peak": peak(route, "carried_clusters"),
        "landing": landing_summary(route),
        "build": build_summary(route),
        "over_share": over_share(route) if cpu_on else None,
        "worst_admitting_nothing": worst_admitting_nothing(route) if cpu_on else None,
        "contention": contention(kept) if cpu_on else None,
        "cpu_unavailable": None if cpu_on else "CPU timing was off",
    }


# ---------------------------------------------------------------- text


def sh_facts_text(sh, size_text):
    """A frame's SH drain facts on one line, or None when it did nothing.
    `sh drain ?` when the record lacks them, as one from before they existed."""
    if all(sh[name] is None for name in SH_FACTS):
        return "sh drain ?"

    def count(name):
        return "?" if sh[name] is None else sh[name]
    parts = []
    if sh["placed_clusters"]:
        parts.append(f"placed {sh['placed_clusters']}/{size_text(sh['placed_bytes'])}")
    if sh["installed_clusters"]:
        parts.append(f"installed {sh['installed_clusters']}/{size_text(sh['installed_bytes'])}")
    if sh["evicted_clusters"]:
        parts.append(f"evicted {sh['evicted_clusters']} ({count('released_words')} words, "
                     f"{count('released_rows')} rows)")
    if sh["staged_bytes"] or sh["copy_commands"]:
        parts.append(f"staged {size_text(sh['staged_bytes'])} x{count('copy_commands')}")
    if sh["slices_landed"]:
        parts.append(f"{sh['slices_landed']} slices")
    if sh["stream_batches"]:
        build = sh["stream_build_ns"]
        parts.append(f"{sh['stream_batches']} batches built in "
                     + ("?" if build is None else f"{build / 1e6:.3f}") + " ms")
    if sh["carried_clusters"]:
        parts.append(f"carried {sh['carried_clusters']}")
    if sh["waiting_clusters"]:
        parts.append(f"waiting {sh['waiting_clusters']} (longest {count('longest_wait_drains')} "
                     f"drains, mandatory {count('longest_mandatory_wait_drains')})")
    if sh["in_hand_bytes"]:
        parts.append(f"in hand {size_text(sh['in_hand_bytes'])}")
    if sh["batch_out"]:
        parts.append("batch out")
    if sh["budget_raised"]:
        parts.append(f"budget raised to {sh['budget_ns'] / 1e6:.1f} ms, landing "
                     + ("?" if sh["landing_bound_bytes"] is None
                        else size_text(sh["landing_bound_bytes"])))
    return "sh " + ", ".join(parts) if parts else None


def phases_table(entries, ns_ms, table):
    """One column per worst frame: each phase's ms, then unattributed and the
    drain total."""
    columns = [entry for entry in entries if entry is not None]
    labels = []
    for entry in columns:
        for label in entry["drain"]["sh"]["phases_ns"] or {}:
            if label not in labels:
                labels.append(label)
    body = []
    for label in labels:
        body.append([label] + [ns_ms((entry["drain"]["sh"]["phases_ns"] or {}).get(label))
                               for entry in columns])
    body.append(["unattributed"] + [ns_ms(entry["drain"]["sh"]["unattributed_ns"])
                                    for entry in columns])
    body.append(["render_sh_drain"] + [ns_ms(entry["stage_ns"]) for entry in columns])
    return table(["phase ms"] + [f"frame {entry['frame']}" for entry in columns], body)


def render_sh_worst_phases(stage, ns_ms, table):
    """The phases of `render_sh_drain`'s worst frame, and of its worst without
    window-close interval rows when that is another frame."""
    out = ["render_sh_drain worst frames by SH drain phase"]
    worst = stage["worst"] if stage else None
    if worst is None:
        return out + ["  render_sh_drain ran on no unmarked route frame"]
    if worst["drain"]["sh"]["phases_ns"] is None:
        return out + ["  no phase times: CPU timing off, SH not streamed, or a record from "
                      "before them"]
    entries = [worst]
    kept = stage["worst_without_window_close"]
    if kept is not None and kept["frame"] != worst["frame"]:
        entries.append(kept)
    return out + phases_table(entries, ns_ms, table)


def render_summed(summed, ns_ms, us_ms, interval_cell, facts_text, table):
    out = ["Worst frames by both streaming drains summed"]
    body = []
    for name, key, why, to_ms in (
            ("CPU lightmap_drain + render_sh_drain", "cpu_ns", "cpu_unavailable", ns_ms),
            ("GPU lightmap drain + SH upload", "gpu_us", "gpu_unavailable", us_ms)):
        figures = summed[key]
        if figures is None:
            body.append([name, "-", "-", "-", "-", "-", summed[why]])
            continue
        for variant, entry in (("", figures["worst"]),
                               (" (no window close)", figures["worst_without_window_close"])):
            if entry is None:
                continue
            worst = figures["worst"]
            if variant and worst is not None and entry["frame"] == worst["frame"]:
                continue
            body.append([name + variant, entry["frame"], to_ms(entry["sum"]),
                         to_ms(entry["lightmap"]), to_ms(entry["sh"]), interval_cell(entry),
                         facts_text(entry["drain"])])
    return out + table(["sum", "frame", "sum ms", "lightmap ms", "sh ms", "interval ms",
                        "frame's drains"], body)


def render_phase_summary(summary, ns_ms, table):
    out = ["SH drain phases over unmarked route drains"]
    if summary is None:
        return out + ["  unavailable: no unmarked route row carries SH phase times"]
    out.append(f"  {summary['drains']} timed SH drains; {summary['install_drains']} placed "
               f"{summary['placed_mib']:.1f} MiB; placement ran in "
               f"{summary['placement_drains']}, which the time per placed MiB covers.")
    body = []
    for phase in summary["phases"]:
        per_mib = phase["ns_per_placed_mib"]
        body.append([phase["phase"], phase["ran"], ns_ms(phase["median_ns"]),
                     ns_ms(phase["max_ns"]), "-" if per_mib is None else ns_ms(per_mib)])
    rest = summary["unattributed"]
    body.append(["unattributed", rest["n"], ns_ms(rest["median_ns"]), ns_ms(rest["max_ns"]), "-"])
    out += table(["phase", "ran", "median ms", "max ms", "ms per placed MiB"], body)
    for kind, name in (("install_drains", "install drains"),
                       ("eviction_drains", "eviction drains (evicted, placed nothing)")):
        dom = summary["dominant"][kind]
        if dom["phase"] is None:
            out.append(f"  {name}: none")
        else:
            share = "-" if dom["share"] is None else f"{dom['share'] * 100:.0f}%"
            out.append(f"  {name}: {dom['drains']}, dominated by {dom['phase']} "
                       f"({share} of their phase time)")
    return out


def render_stream(stream, ns_ms, size_text, table):
    """The write stream's figures: what AC 60 and AC 61 of
    `streaming-frame-bounds--sh-pool` read from a stream run."""
    out = ["SH write stream over unmarked route rows"]
    if stream is None:
        return out + ["  unavailable: no unmarked route row carries the stream's fields"]

    def at(entry, text):
        return "-" if entry is None else f"{text(entry['value'])} (frame {entry['frame']})"
    out.append(f"  in hand peak: {at(stream['in_hand_peak'], size_text)}")
    out.append(f"  longest wait: {at(stream['longest_wait'], lambda v: f'{v} drains')}; "
               f"mandatory: {at(stream['longest_mandatory_wait'], lambda v: f'{v} drains')}")
    out.append(f"  carried departures peak: {at(stream['carried_peak'], str)}")
    landing = stream["landing"]
    if landing is None:
        out.append("  landings: none")
    else:
        large = landing["large"]
        out.append(f"  landings: {landing['landings']} drains installed; slowest "
                   f"{landing['slowest']['drains']} drains after placement "
                   f"({size_text(landing['slowest']['bytes'])}, frame "
                   f"{landing['slowest']['frame']}); largest "
                   f"{size_text(landing['largest']['bytes'])} in "
                   f"{landing['largest']['drains']} drains (frame {landing['largest']['frame']})")
        out.append(f"  large clusters (>= {size_text(landing['large_min_bytes'])}): "
                   f"{large['n']} landed, median {large['median_drains']} drains, "
                   f"max {large['max_drains']} drains"
                   if large["n"] else
                   f"  large clusters (>= {size_text(landing['large_min_bytes'])}): none landed")
    build = stream["build"]
    if build is None:
        out.append("  stream build: unrecorded")
    else:
        per_mib = build["build_ns_per_mib"]
        out.append(f"  stream build: {build['batches']} batches, {ns_ms(build['build_ns'])} ms "
                   f"for {size_text(build['staged_bytes'])} staged, "
                   f"{'-' if per_mib is None else ns_ms(per_mib)} ms per MiB; "
                   f"{build['staging_created']} staging buffers created"
                   + (f" (frames {', '.join(map(str, build['staging_created_frames']))})"
                      if build["staging_created_frames"] else ""))
    if stream["cpu_unavailable"]:
        return out + [f"  frame-thread figures unavailable: {stream['cpu_unavailable']}"]
    share = stream["over_share"]
    worst = share["worst"]
    out.append(f"  render_sh_drain over SH's {ns_ms(share['share_ns'])} ms share: "
               f"{share['over']} of {share['timed']} frames"
               + ("" if worst is None else
                  f", worst {ns_ms(worst['ns'])} ms (frame {worst['frame']})"))
    nothing = stream["worst_admitting_nothing"]
    out.append("  worst render_sh_drain admitting nothing: "
               + ("-" if nothing is None else
                  f"{ns_ms(nothing['ns'])} ms (frame {nothing['frame']})"))
    rows = stream["contention"]
    if rows is None:
        return out + ["  stream building vs idle: unrecorded"]
    out.append("  Frame thread outside both streaming drains (work - lightmap_drain - "
               "render_sh_drain), frames the stream thread built during vs idle, "
               "window-close rows left out:")
    building, idle = rows["building"], rows["idle"]
    body = [["outside drains", building["frames"], ns_ms(building["outside_drains"]["median_ns"]),
             ns_ms(building["outside_drains"]["p99_ns"]), idle["frames"],
             ns_ms(idle["outside_drains"]["median_ns"]),
             ns_ms(idle["outside_drains"]["p99_ns"])]]
    for label in building["stages"]:
        b, i = building["stages"][label], idle["stages"][label]
        if not b["n"] and not i["n"]:
            continue
        body.append([label, b["n"], ns_ms(b["median_ns"]), ns_ms(b["p99_ns"]), i["n"],
                     ns_ms(i["median_ns"]), ns_ms(i["p99_ns"])])
    out += table(["stage", "building n", "median ms", "p99 ms", "idle n", "median ms",
                  "p99 ms"], body, indent="    ")
    busy = building["busy_ns"]
    if busy and busy["n"]:
        out.append(f"    stream thread busy on building frames: median {ns_ms(busy['median_ns'])}"
                   f" ms, p99 {ns_ms(busy['p99_ns'])} ms")
    return out
