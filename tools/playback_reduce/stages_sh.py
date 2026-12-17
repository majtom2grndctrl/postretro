"""Stages mode's SH drain view: each frame's SH drain facts and phase times,
the worst frames by both streaming drains summed, and the SH phase summary
over the run."""

from .common import is_int, nearest_rank

# The SH drain's counted facts, `drain.sh_<name>` on a row.
SH_FACTS = ("evicted_clusters", "released_words", "released_rows", "staged_bytes",
            "copy_commands", "placed_clusters", "placed_bytes", "installed_clusters",
            "installed_bytes")
MIB = 1 << 20


def sh_facts(row):
    """A frame's SH drain facts from its own row. A field the record lacks
    reads None. `phases_ns` is None with CPU timing off, on a frame whose
    drain stage did not run, and where SH does not stream; `unattributed_ns`
    is `render_sh_drain` less every phase, the time outside the meter."""
    drain = row.get("drain") or {}
    out = {name: drain.get(f"sh_{name}") for name in SH_FACTS}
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
    ran it, its time per placed MiB over install drains (those that placed:
    placement and its payload work run there, the build on the stream
    thread), and the phase that dominates install drains and eviction drains
    (evicted, placed nothing). Unattributed is `render_sh_drain` less every
    phase."""
    drains = [row for row in route
              if isinstance((row.get("drain") or {}).get("sh_phases_ns"), dict)]
    if not drains:
        return None
    labels = phase_labels(drains)
    installs = [row for row in drains if (placed(row["drain"], "bytes") or 0) > 0]
    evictions = [row for row in drains if (row["drain"].get("sh_evicted_clusters") or 0) > 0
                 and not (placed(row["drain"], "clusters") or 0)]
    placed_mib = sum(placed(row["drain"], "bytes") for row in installs) / MIB
    phases = []
    for label in labels:
        values = [row["drain"]["sh_phases_ns"].get(label) for row in drains]
        ran = [value for value in values if value]
        on_installs = sum(row["drain"]["sh_phases_ns"].get(label, 0) for row in installs)
        phases.append({
            "phase": label, "ran": len(ran),
            "median_ns": nearest_rank(ran, 50), "max_ns": max(ran) if ran else None,
            "ns_per_placed_mib": on_installs / placed_mib if placed_mib else None,
        })
    rest = [sh_facts(row)["unattributed_ns"] for row in drains]
    rest = [value for value in rest if value is not None]
    return {
        "drains": len(drains),
        "install_drains": len(installs),
        "placed_mib": placed_mib,
        "phases": phases,
        "unattributed": {"n": len(rest), "median_ns": nearest_rank(rest, 50),
                         "max_ns": max(rest) if rest else None},
        "dominant": {"install_drains": dominant(installs, labels),
                     "eviction_drains": dominant(evictions, labels)},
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
               f"{summary['placed_mib']:.1f} MiB.")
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
