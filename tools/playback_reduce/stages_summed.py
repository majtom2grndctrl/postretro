"""Stages mode's summed worst frames: the frames whose lightmap and SH
drains took longest together, by CPU and by GPU, each with the generation
zeroing that landed in it."""


def cpu_sum(row):
    cpu = row.get("cpu_ns") or {}
    lightmap, sh = cpu.get("lightmap_drain"), cpu.get("render_sh_drain")
    if lightmap is None and sh is None:
        return None
    return {"sum": (lightmap or 0) + (sh or 0), "lightmap": lightmap, "sh": sh}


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
             "sh": figures["sh"], "zeroing": zeroing_landed(row)}
    entry.update(interval_of(row["frame"], by_frame))
    entry["drain"] = drain_facts(row)
    return entry


def summed_worst_frames(route, kept, cpu_on, by_frame, interval_of, drain_facts):
    """Worst by `lightmap_drain` + `render_sh_drain` CPU (ns), and by the
    lightmap drain's and SH upload's GPU spans (µs), each with and without
    frames whose interval row closes a playback window. Each names the
    generation zeroing that landed in its frame."""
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
    out = ["Worst frames by both streaming drains summed (zeroing landed: the growth "
           "zeroing in that frame, no GPU span of its own)"]
    body = []
    for name, key, why, to_ms in (
            ("CPU lightmap_drain + render_sh_drain", "cpu_ns", "cpu_unavailable", ns_ms),
            ("GPU lightmap drain + SH upload", "gpu_us", "gpu_unavailable", us_ms)):
        figures = summed[key]
        if figures is None:
            body.append([name, "-", "-", "-", "-", "-", "-", summed[why]])
            continue
        for variant, entry in (("", figures["worst"]),
                               (" (no window close)", figures["worst_without_window_close"])):
            if entry is None:
                continue
            worst = figures["worst"]
            if variant and worst is not None and entry["frame"] == worst["frame"]:
                continue
            body.append([name + variant, entry["frame"], to_ms(entry["sum"]),
                         to_ms(entry["lightmap"]), to_ms(entry["sh"]),
                         zeroing_text(entry["zeroing"], size_text), interval_cell(entry),
                         facts_text(entry["drain"])])
    return out + table(["sum", "frame", "sum ms", "lightmap ms", "sh ms", "zeroing landed",
                        "interval ms", "frame's drains"], body)
