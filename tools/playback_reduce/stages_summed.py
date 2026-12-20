"""Stages mode's summed worst frames: the frames whose lightmap, probe and SH
drains took longest together, by CPU and by GPU, each with the generation
zeroing that landed in it."""

# Each streaming drain's CPU stage and GPU span, in frame order.
CPU_DRAINS = (("lightmap", "lightmap_drain"), ("probe", "probe_drain"), ("sh", "render_sh_drain"))
GPU_DRAINS = (("lightmap", "lightmap_drain_us"), ("probe", "probe_writes_us"),
              ("sh", "sh_upload_us"))


def drains_sum(values, drains):
    """Each drain's figure and their sum; None when none ran. A drain that did
    not run, or that a record from before its column lacks, adds nothing."""
    figures = {name: values.get(column) for name, column in drains}
    if all(figure is None for figure in figures.values()):
        return None
    return {"sum": sum(figure or 0 for figure in figures.values()), **figures}


def cpu_sum(row):
    return drains_sum(row.get("cpu_ns") or {}, CPU_DRAINS)


def zeroing_landed(row):
    """The generation zeroing that landed in a frame, counted on the frame
    whose drain took the upload thread's report: the layers zeroed for each
    lightmap pool's growth and the bytes for SH's. The zeroing is queue
    writes with no GPU span of its own, so it adds no time to a GPU sum and
    stands beside it. A field the record lacks reads None."""
    drain = row.get("drain") or {}
    return {"lightmap_layers": drain.get("lightmap_pool_growth_layers_zeroed"),
            "mask_layers": drain.get("mask_pool_growth_layers_zeroed"),
            "sh_bytes": drain.get("sh_growth_zeroed_bytes")}


def gpu_sum(row):
    return drains_sum(row.get("gpu") or {}, GPU_DRAINS)


def summed_worst(rows, of, interval_of, drain_facts, by_frame):
    """The frame among `rows` whose streaming drains sum largest under `of`, earliest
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
    entry = {"frame": row["frame"], **figures, "zeroing": zeroing_landed(row)}
    entry.update(interval_of(row["frame"], by_frame))
    entry["drain"] = drain_facts(row)
    return entry


def summed_worst_frames(route, kept, cpu_on, by_frame, interval_of, drain_facts):
    """Worst by `lightmap_drain` + `probe_drain` + `render_sh_drain` CPU (ns),
    and by the drains' GPU spans (µs), each with and without frames whose
    interval row closes a playback window. Each names the generation zeroing
    that landed in its frame."""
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
            "no unmarked route row carries a GPU span for any drain",
    }


def zeroing_text(zeroing, size_text):
    """The zeroing that landed in a summed worst frame, `-` for none."""
    parts = []
    for key, name in (("lightmap_layers", "lightmap"), ("mask_layers", "mask")):
        if zeroing[key]:
            parts.append(f"{name} {zeroing[key]} layers")
    if zeroing["sh_bytes"]:
        parts.append(f"sh {size_text(zeroing['sh_bytes'])}")
    return ", ".join(parts) or "-"


def render_summed(summed, ns_ms, us_ms, interval_cell, facts_text, size_text, table):
    out = ["Worst frames by every streaming drain summed (zeroing landed: the growth "
           "zeroing in that frame, no GPU span of its own)"]
    body = []
    for name, key, why, to_ms in (
            ("CPU lightmap_drain + probe_drain + render_sh_drain", "cpu_ns", "cpu_unavailable",
             ns_ms),
            ("GPU lightmap drain + probe writes + SH upload", "gpu_us", "gpu_unavailable", us_ms)):
        figures = summed[key]
        if figures is None:
            body.append([name] + ["-"] * 7 + [summed[why]])
            continue
        for variant, entry in (("", figures["worst"]),
                               (" (no window close)", figures["worst_without_window_close"])):
            if entry is None:
                continue
            worst = figures["worst"]
            if variant and worst is not None and entry["frame"] == worst["frame"]:
                continue
            body.append([name + variant, entry["frame"], to_ms(entry["sum"]),
                         to_ms(entry["lightmap"]), to_ms(entry["probe"]), to_ms(entry["sh"]),
                         zeroing_text(entry["zeroing"], size_text), interval_cell(entry),
                         facts_text(entry["drain"])])
    return out + table(["sum", "frame", "sum ms", "lightmap ms", "probe ms", "sh ms",
                        "zeroing landed", "interval ms", "frame's drains"], body)
