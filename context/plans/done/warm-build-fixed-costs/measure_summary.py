"""Tables for measure.sh output: python3 -I measure_summary.py <label dir>.

Per map, one markdown table: rows are the Build Summary rows (sub-rows marked
with a leading "·"), then Total, the sum of top-level rows, the residual
(Total less that sum), wall and peak RSS from /usr/bin/time, and the [cache]
lines for lightmap and shadowmask layers and SH ray records; columns are cold,
no-op, light and brush. Then layers missed against layers changed (from the
chart-hash dumps), the exactness verdicts, and the M3 CPU window. Writes
<label dir>/summary.md and prints it.

The residual sums top-level rows only. A sub-row is part of its parent's time
or, like `TexelSteps (CPU sum)`, summed worker time, so it never counts. From
Task 5 the Summary prints `SH bound` and `Lightmap bound` as Packing sub-rows;
a baseline binary prints them as top-level rows though Packing times them, so
the residual leaves them out at depth 0 too, and the as-printed sum of depth-0
rows is shown beside it. Each printed row is rounded to 10 ms, so the residual
carries up to ±5 ms per summed row; the table states that bound.
"""

import os
import re
import sys

M1_RUNS = [("cold", "cold"), ("noop", "no-op"), ("light", "light"), ("brush", "brush")]
# Printed top-level by a pre-Task-5 binary, timed inside Packing.
INSIDE_PACKING = {"SH bound", "Lightmap bound"}
ROW = re.compile(r"^( +)(\S.*?)\s+(\d+\.\d+)s(\s.*)?$")


def read(path):
    try:
        with open(path, errors="replace") as f:
            return f.read()
    except FileNotFoundError:
        return None


# ---------------------------------------------------------------- run logs


def parse_summary(text):
    """Build Summary rows: [(depth, label, seconds, parent)], Total."""
    rows, total, parent, on = [], None, None, False
    for line in (text or "").splitlines():
        if line.startswith("Build Summary:"):
            on = True
            continue
        if not on:
            continue
        if not line.strip():
            break
        m = ROW.match(line)
        if not m:
            continue
        indent, label, secs = len(m.group(1)), m.group(2).strip(), float(m.group(3))
        if label == "Total":
            total = secs
            break
        depth = max(0, (indent - 2) // 2)
        if depth == 0:
            parent = label
        rows.append((depth, label, secs, parent))
    return rows, total


def parse_time(text):
    out = {}
    for line in (text or "").splitlines():
        m = re.match(r"\s*([\d.]+) real", line)
        if m:
            out["wall"] = float(m.group(1))
        m = re.match(r"\s*(\d+)\s+maximum resident set size", line)
        if m:
            out["rss"] = int(m.group(1))
    return out


def parse_cache(text):
    c = {"raw": [], "lm_missed": [], "lm_hit": []}
    for line in (text or "").splitlines():
        if "[cache]" not in line:
            continue
        msg = line.split("[cache]", 1)[1].strip()
        m = re.match(r"lightmap layer (\d+): placements \S+, encode memo (hit|miss)", msg)
        if m:
            (c["lm_hit"] if m.group(2) == "hit" else c["lm_missed"]).append(int(m.group(1)))
            continue
        m = re.match(r"lightmap layer encode: (\d+) of (\d+) layer", msg)
        if m:
            c["lm_layers"] = (int(m.group(1)), int(m.group(2)))
        m = re.match(r"shadowmask layer: (\d+) of (\d+) layer", msg)
        if m:
            c["sm_layers"] = (int(m.group(1)), int(m.group(2)))
        m = re.match(r"(lightmap_section|shadowmask_atlas|sh_base_volume|sh_analysis|direct_sh_section) (hit|miss)$", msg)
        if m:
            c[m.group(1)] = m.group(2)
        m = re.match(r"lightmap inert verdict: (\d+) of (\d+) partition\(s\) read, (\d+) inert, (\d+) live, in ([\d.]+) ms", msg)
        if m:
            c["verdict"] = tuple(int(g) for g in m.groups()[:4]) + (float(m.group(5)),)
        m = re.match(r"lightmap block memo: (\d+) of (\d+) block\(s\) hit, keyed in ([\d.]+) ms", msg)
        if m:
            c["blocks"] = (int(m.group(1)), int(m.group(2)), float(m.group(3)))
        if msg.startswith("sh_ray_records"):
            c["sh_raw"] = msg
            for kind in ("patch", "probe"):
                m = re.search(kind + r" rays (\d+) re-traced.*?, (\d+) re-evaluated of (\d+)", msg)
                if m:
                    c[kind] = tuple(int(g) for g in m.groups())
                m = re.search(kind + r" rays .*?also traced: (\d+)", msg)
                if m:
                    c[kind + "_also"] = int(m.group(1))
                # From Task 19: rays the chunk memo served, and of those the
                # patch rays re-evaluated at a later bounce anyway.
                seg = msg.split(kind + " rays", 1)[1].split("; probe rays", 1)[0] if kind + " rays" in msg else ""
                m = re.search(r"(\d+) served by the chunk memo(?: \((\d+) of the served re-evaluated at a later bounce\))?", seg)
                if m:
                    c[kind + "_served"] = (int(m.group(1)), int(m.group(2) or 0))
        m = re.match(r"sh_ray_chunk: (.*); (\d+) entries written; keys ([\d.]+) ms \(CPU, summed over workers\), "
                     r"face sources ([\d.]+) ms \(wall\)", msg)
        if m:
            passes = {}
            for name, hit, miss in re.findall(r"(later bounce \d|probe gather) (\d+) hit, (\d+) missed", m.group(1)):
                passes[name] = (int(hit), int(miss))
            c["chunk"] = {"passes": passes, "written": int(m.group(2)), "keys_ms": float(m.group(3)),
                          "faces_ms": float(m.group(4))}
        if (
            msg.startswith("lightmap layer encode")
            or msg.startswith("shadowmask layer")
            or msg.startswith("sh_ray_records")
            or msg.startswith("lightmap_section")
            or msg.startswith("shadowmask_atlas")
            or re.match(r"lightmap inert verdict: \d+ of", msg)
            or msg.startswith("lightmap block memo")
            or msg.startswith("sh_ray_chunk")
            or msg.startswith("sh_analysis")
            or msg.startswith("direct_sh_section")
        ):
            c["raw"].append(msg)
    return c


# From Task 14: one line per partition window (the fused pass, and the
# shadowmask-only pass when it runs), and the gate's admission line.
WINDOW = re.compile(
    r"lightmap partition window: (\d+) partition\(s\), at most (\d+) admitted at once charging (\d+) bytes "
    r"of a (\d+)-byte share; resident partitions peaked at (\d+) record bytes"
)


def parse_window(text):
    """[(partitions, most admitted, most charged, share, resident peak)]."""
    return [tuple(int(g) for g in m.groups()) for m in WINDOW.finditer(text or "")]


def gate_span_ms(jsonl):
    """Telemetry ms from the Lightmap Bake begin event to the working-set gate's
    log line: the gate's admission survey plus whatever precedes it in the
    stage (the survey is not timed on its own). None without both events."""
    begin = gate = None
    for line in (jsonl or "").splitlines():
        if begin is None and '"stage":"Lightmap Bake","transition":"begin"' in line:
            m = re.search(r'"t_ms":(\d+)', line)
            begin = int(m.group(1)) if m else None
        elif begin is not None and "Lightmap working-set gate" in line:
            m = re.search(r'"t_ms":(\d+)', line)
            gate = int(m.group(1)) if m else None
            break
    return None if begin is None or gate is None else gate - begin


SH_GATE = re.compile(r"\[Compiler\] (SH [\w ]+?) working-set gate: estimated peak (\d+) bytes")


def parse_sh_gates(text):
    """{gate name: predicted peak bytes} from the SH working-set gate lines."""
    return {m.group(1): int(m.group(2)) for m in SH_GATE.finditer(text or "")}


def parse_telemetry(jsonl):
    """Launch epoch (ms), stage spans {stage: (begin ms, finish ms)}, and the
    time of the `[cache] sh_analysis` line, from the run's telemetry."""
    tele = {"epoch": None, "spans": {}, "sh_analysis_ms": None, "begins": []}
    for line in (jsonl or "").splitlines():
        t = re.search(r'"t_ms":(\d+)', line)
        t = int(t.group(1)) if t else None
        if '"kind":"run_start"' in line:
            m = re.search(r'"epoch_ms":(\d+)', line)
            tele["epoch"] = int(m.group(1)) if m else None
        m = re.search(r'"stage":"([^"]+)","transition":"(begin|finish)"', line)
        if m and t is not None:
            span = tele["spans"].setdefault(m.group(1), [None, None])
            if m.group(2) == "begin":
                span[0] = t if span[0] is None else span[0]
                tele["begins"].append(t)
            else:
                span[1] = t
        if '[cache] sh_analysis ' in line and t is not None:
            tele["sh_analysis_ms"] = t
    return tele


def read_samples(stem):
    """[(t s, pid, %cpu, cputime s, rss KiB or None, comm)] from <stem>.samples.
    Samples before RSS was sampled have five fields."""
    out = []
    for line in (read(stem + ".samples") or "").splitlines():
        f = line.split(None, 5)
        if len(f) == 6 and f[4].isdigit():
            out.append((float(f[0]), int(f[1]), float(f[2]), cputime(f[3]), int(f[4]), os.path.basename(f[5])))
        else:
            f = line.split(None, 4)
            if len(f) == 5:
                out.append((float(f[0]), int(f[1]), float(f[2]), cputime(f[3]), None, os.path.basename(f[4])))
    return out


def span_peak_rss(run, stage):
    """Peak sampled prl-build RSS (bytes) inside a stage's telemetry span."""
    span = run["tele"]["spans"].get(stage)
    if not span or span[0] is None or span[1] is None:
        return None
    lo, hi = span[0] / 1000.0, span[1] / 1000.0
    vals = [rss for t, _, _, _, rss, comm in run["samples"] if comm == "prl-build" and rss and lo <= t <= hi]
    return max(vals) * 1024 if vals else None


def stage_entries(inventory_path, run, stage):
    """Entries the cold build wrote during a stage: (count, stored, raw, largest
    raw, its stored). SH Analysis has no stage event: its window runs from its
    [cache] line to the next stage's begin."""
    inv = read(inventory_path)
    tele = run["tele"]
    if not inv or tele["epoch"] is None:
        return None
    if stage == "SH Analysis":
        lo = tele["sh_analysis_ms"]
        later = [b for b in tele["begins"] if lo is not None and b > lo]
        hi = min(later) if later else None
    else:
        lo, hi = tele["spans"].get(stage, (None, None))
    if lo is None or hi is None:
        return None
    files = []
    for line in inv.splitlines():
        f = line.split()
        if len(f) != 4:
            continue
        t = int(f[3]) / 1e6 - tele["epoch"]
        if lo <= t <= hi + 50:  # ms clock rounding; stages run back to back
            files.append((int(f[1]), int(f[2]) if f[2] != "-" else int(f[1])))
    if not files:
        return (0, 0, 0, 0, 0)
    big = max(files, key=lambda x: x[1])
    return (len(files), sum(x[0] for x in files), sum(x[1] for x in files), big[1], big[0])


def parse_faces(text):
    """Face re-bake figures (M2) from a build's log. Absent lines read as None,
    except counts whose absence means zero (oversize cuts, coplanar conflicts,
    ownership drops, cut-group re-bakes)."""
    text = text or ""
    f = {}
    m = re.search(r"Total faces \(after brush-side extraction\): (\d+)", text)
    f["extracted"] = int(m.group(1)) if m else None  # --verbose only
    m = re.search(r"prl_build::geometry\] Faces: (\d+)", text)
    f["drawn"] = int(m.group(1)) if m else None  # --verbose only
    m = re.search(r"cut (\d+) oversize lightmap face\(s\) into (\d+) sub-faces; (\d+) faces in all", text)
    f["cuts"] = tuple(int(g) for g in m.groups()) if m else (0, 0, None)
    m = re.search(r"Watertightness \(edge parity\): (\d+) odd-covered", text)
    f["odd_spans"] = int(m.group(1)) if m else (0 if "world geometry is closed" in text else None)
    m = re.search(r"Coplanar dedup resolved (\d+) brush-side conflict", text)
    f["coplanar"] = int(m.group(1)) if m else 0
    f["owner_drops"] = len(re.findall(r"lost its specular mask channel on face|is not among the estimated specular mask owners", text))
    f["cut_group_rebakes"] = len(re.findall(r"shadowmask layer \d+: memo hit, re-baked with its cut group", text))
    m = re.search(r"OctahedralShVolume: grid (\d+)x(\d+)x(\d+) = (\d+) probes \((\d+) valid, (\d+) invalid\).*?"
                  r"depth E\[d\] mean ([\d.]+)m / max ([\d.]+)m", text)
    f["sh_grid"] = (tuple(int(g) for g in m.groups()[:6]) + (float(m.group(7)), float(m.group(8)))) if m else None
    m = re.search(r"lightmap stage predicted peak (\d+) MiB", text)
    f["lm_predicted_mib"] = int(m.group(1)) if m else None  # --verbose only
    return f


def load_run(stem):
    out = read(stem + ".out")
    if out is None:
        return None
    rows, total = parse_summary(out)
    err = read(stem + ".err")
    return {
        "rows": rows,
        "total": total,
        "time": parse_time(read(stem + ".time")),
        "cache": parse_cache(err),
        "window": parse_window(err),
        "gate_ms": gate_span_ms(read(stem + ".jsonl")),
        "sh_gates": parse_sh_gates(err),
        "faces": parse_faces(err),
        "tele": parse_telemetry(read(stem + ".jsonl")),
        "samples": read_samples(stem),
        "err": err or "",
    }


def top_sums(run):
    printed = sum(s for d, l, s, _ in run["rows"] if d == 0)
    nested = sum(s for d, l, s, _ in run["rows"] if d == 0 and l not in INSIDE_PACKING)
    return printed, nested


def rounding_bound(run):
    """The most the printed rows' rounding can move the residual, in s."""
    return 0.005 * sum(1 for d, l, _, _ in run["rows"] if d == 0 and l not in INSIDE_PACKING)


# ---------------------------------------------------------- chart dumps


class Postcard:
    def __init__(self, data):
        self.d, self.i = data, 0

    def raw(self, n):
        b = self.d[self.i : self.i + n]
        if len(b) != n:
            raise ValueError("truncated postcard")
        self.i += n
        return b

    def var(self):
        shift = value = 0
        while True:
            b = self.d[self.i]
            self.i += 1
            value |= (b & 0x7F) << shift
            if not b & 0x80:
                return value
            shift += 7

    def zig(self):
        v = self.var()
        return (v >> 1) ^ -(v & 1)

    def boolean(self):
        return bool(self.raw(1)[0])


def read_index(path):
    """chart_dump IndexFile (format version 1) -> list of record tuples."""
    data = read_bytes(path)
    if data is None:
        return None
    p = Postcard(data)
    if p.raw(4) != b"PRCD":
        raise ValueError(f"{path}: bad magic")
    version = p.var()
    if version != 1:
        raise ValueError(f"{path}: chart dump format {version}, parser knows 1")
    p.var()  # kind
    p.boolean()  # texels
    records = []
    for _ in range(p.var()):
        face, sub = p.var(), p.var()
        fingerprint, width, height, padding = p.var(), p.var(), p.var(), p.var()
        origin = (p.zig(), p.zig())
        block, bx, by, layer, lx, ly = (p.var() for _ in range(6))
        transposed = p.boolean()
        scale = p.var()
        doff = (p.var(), p.var())
        ddims = (p.var(), p.var())
        owners = tuple(p.var() for _ in range(4))
        for _ in range(p.var()):
            p.var(), p.var(), p.var()  # plane kind, offset, len
        hashes = tuple((p.var(), p.raw(32)) for _ in range(p.var()))
        records.append(
            {
                "key": (face, sub),
                "layer": layer,
                "content": (fingerprint, width, height, padding, origin, lx, ly, transposed,
                            scale, doff, ddims, owners, hashes),
            }
        )
    if p.i != len(data):
        raise ValueError(f"{path}: {len(data) - p.i} trailing bytes")
    return records


def read_bytes(path):
    try:
        with open(path, "rb") as f:
            return f.read()
    except FileNotFoundError:
        return None


def layers_changed(base_dir, edit_dir, kind):
    """Layers whose chart records differ, by bake layer index. A record is
    compared by content and placement within its layer, not by face index,
    which a brush edit can shift."""
    base = read_index(os.path.join(base_dir, kind + ".index"))
    edit = read_index(os.path.join(edit_dir, kind + ".index"))
    if base is None and edit is None:
        return None
    per = {}
    for side, records in (("base", base or []), ("edit", edit or [])):
        for r in records:
            per.setdefault(r["layer"], {"base": [], "edit": []})[side].append(r["content"])
    changed, charts = [], 0
    for layer, sides in sorted(per.items()):
        b, e = sorted(sides["base"]), sorted(sides["edit"])
        if b != e:
            changed.append(layer)
            remaining = list(b)
            for c in e:
                if c in remaining:
                    remaining.remove(c)
                else:
                    charts += 1
    return {"changed": changed, "layers": len(per), "charts_changed": charts,
            "records": (len(base or []), len(edit or []))}


# ---------------------------------------------------------------- M3


def cputime(text):
    parts = text.split(":")
    secs = 0.0
    for p in parts:
        secs = secs * 60 + float(p)
    return secs


def m3_report(stem, run):
    samples = [(t, pid, pc, ct, comm) for t, pid, pc, ct, _, comm in read_samples(stem)]
    m = re.search(r"^\s*([\d.]+)s\s+Lightmap bake\.\.\.", run["err"], re.M)
    row = next((s for d, l, s, _ in run["rows"] if d == 0 and l == "Lightmap Bake"), None)
    lines = []
    if not m or row is None:
        return ["Lightmap Bake window not found (no begin line or no Summary row)."]
    begin, end = float(m.group(1)), float(m.group(1)) + row
    # prl-build's cumulative CPU time, interpolated at the window edges.
    prl = sorted((t, ct) for t, pid, pc, ct, comm in samples if comm == "prl-build")

    def at(t):
        if not prl:
            return None
        if t <= prl[0][0]:
            return prl[0][1] if t >= prl[0][0] - 1.5 else None
        for (t0, c0), (t1, c1) in zip(prl, prl[1:]):
            if t0 <= t <= t1:
                return c0 + (c1 - c0) * (t - t0) / (t1 - t0) if t1 > t0 else c0
        return prl[-1][1] if t <= prl[-1][0] + 1.5 else None

    c0, c1 = at(begin), at(end)
    by_t = {}
    for t, pid, pc, ct, comm in samples:
        by_t[t] = by_t.get(t, 0.0) + pc
    inside = [pc for t, pc in by_t.items() if begin <= t <= end]
    lines.append(f"Lightmap Bake window: {begin:.2f}–{end:.2f} s after launch ({row:.2f} s wall, begin line plus Summary row)")
    if c0 is not None and c1 is not None and row > 0:
        lines.append(f"average busy cores (prl-build CPU time delta / wall): {(c1 - c0) / row:.2f} ({c1 - c0:.1f} CPU-s)")
    else:
        lines.append("average busy cores: samples do not cover the window")
    if inside:
        lines.append(f"mean ps %cpu / 100 over {len(inside)} samples in the window (ps %cpu is a decaying average): {sum(inside) / len(inside) / 100:.2f}")
    if prl and run["time"].get("wall"):
        lines.append(f"whole build: {prl[-1][1] / run['time']['wall']:.2f} busy cores ({prl[-1][1]:.0f} CPU-s by the last sample, {run['time']['wall']:.1f} s wall)")
    for pat in (r"lightmap stage predicted peak .*", r"Lightmap working-set gate: .*"):
        g = re.search(pat, run["err"])
        if g:
            lines.append("log: " + g.group(0))
    fc = run["faces"]
    lines.append(
        f"faces: {fc['extracted']} extracted, {fc['drawn']} drawn (geometry); oversize cut {fc['cuts'][0]} into {fc['cuts'][1]} sub-faces"
        f"{'' if fc['cuts'][2] is None else ', %d faces in all' % fc['cuts'][2]}; "
        f"ownership drops {fc['owner_drops']}; watertight odd spans {fc['odd_spans']}; coplanar conflicts {fc['coplanar']}")
    if fc["sh_grid"]:
        g = fc["sh_grid"]
        lines.append(f"SH base volume: grid {g[0]}x{g[1]}x{g[2]} = {g[3]} probes, {g[4]} valid, {g[5]} invalid; depth E[d] mean {g[6]:.2f} m, max {g[7]:.2f} m")
    for gate, bytes_ in run["sh_gates"].items():
        lines.append(f"{gate} working-set gate: predicted peak {bytes_} bytes ({mib(bytes_)})")
    for stage in ("SH Bake", "Direct SH Bake", "Lightmap Bake"):
        peak = span_peak_rss(run, stage)
        if peak:
            lines.append(f"peak sampled RSS in {stage}: {mib(peak)}")
    inv = os.path.join(os.path.dirname(os.path.dirname(stem)), "cache-m3.inventory")
    for stage in ("SH Bake", "SH Analysis", "Direct SH Bake"):
        e = stage_entries(inv, run, stage) if os.path.exists(inv) else None
        if e:
            lines.append(f"cache entries written in {stage}: {e[0]}, stored {mib(e[1])}, raw {mib(e[2])}; largest raw {mib(e[3])}, stored {mib(e[4])}")
    if run["window"]:
        for parts, admitted, charged, share, resident in run["window"]:
            lines.append(f"partition window: {parts} partitions, at most {admitted} admitted at once charging {charged} bytes "
                         f"({mib(charged)}) of a {share}-byte share ({mib(share)}); peak resident partition bytes {resident} ({mib(resident)})")
        if run["gate_ms"] is not None:
            lines.append(f"gate span (Lightmap Bake begin to gate line, telemetry): {run['gate_ms']} ms")
    else:
        lines.append("peak resident partition bytes: not exposed by the baseline's logs (the --verbose predicted peak above prices a fixed window of partitions; no observed figure is logged)")
    return lines


# ---------------------------------------------------------------- tables


def fmt_s(v):
    return "" if v is None else f"{v:.2f}"


def mib(v):
    return "" if v is None else f"{v / 1048576:.0f} MiB"


def map_section(label_dir, name, throttled):
    runs_dir = os.path.join(label_dir, name, "runs")
    out = [f"## {name}", ""]
    if throttled:
        out += ["**THROTTLED: not a timing measurement.**", ""]
    edits = read(os.path.join(label_dir, name, "edits.txt"))
    if edits:
        heads = [l for l in edits.splitlines() if l.startswith(("light:", "brush:"))]
        out += ["Edits: " + "; ".join(heads), ""]

    runs = {key: load_run(os.path.join(runs_dir, key)) for key, _ in M1_RUNS}
    if any(runs.values()):
        cols = [(k, h) for k, h in M1_RUNS]
        out.append("| row | " + " | ".join(h for _, h in cols) + " |")
        out.append("|---|" + "---:|" * len(cols))
        order = []
        for k, _ in cols:
            for d, l, s, p in (runs[k] or {"rows": []})["rows"]:
                key = (d, l, p if d else None)
                if key not in order:
                    order.append(key)
        for d, l, p in order:
            cells = []
            for k, _ in cols:
                r = runs[k]
                v = None
                if r:
                    for rd, rl, rs, rp in r["rows"]:
                        if (rd, rl, rp if rd else None) == (d, l, p):
                            v = rs
                            break
                cells.append(fmt_s(v))
            out.append(f"| {'· ' * d}{l} | " + " | ".join(cells) + " |")

        def line(title, fn, optional=False):
            cells = [fn(runs[k]) if runs[k] else "" for k, _ in cols]
            if optional and not any(cells):
                return  # a row a pre-Task-10/14 binary never logs
            out.append(f"| **{title}** | " + " | ".join(cells) + " |")

        line("Total", lambda r: fmt_s(r["total"]))
        line("Σ top-level (bounds in Packing)", lambda r: fmt_s(top_sums(r)[1]))
        line("residual (Total − Σ)", lambda r: fmt_s(r["total"] - top_sums(r)[1]) if r["total"] is not None else "")
        line("residual rounding (±)", lambda r: f"{rounding_bound(r):.3f}")
        line("Σ top-level as printed", lambda r: fmt_s(top_sums(r)[0]))
        line("wall (time)", lambda r: fmt_s(r["time"].get("wall")))
        line("peak RSS", lambda r: mib(r["time"].get("rss")))
        line("lightmap_section", lambda r: r["cache"].get("lightmap_section", ""))
        line("lightmap layers hit", lambda r: "%d of %d" % r["cache"]["lm_layers"] if "lm_layers" in r["cache"] else "")
        line("lightmap layers missed", lambda r: (",".join(map(str, r["cache"]["lm_missed"])) or "none") if "lm_layers" in r["cache"] else "")
        line("shadowmask_atlas", lambda r: r["cache"].get("shadowmask_atlas", ""))
        line("shadowmask layers hit", lambda r: "%d of %d" % r["cache"]["sm_layers"] if "sm_layers" in r["cache"] else "")
        line("lightmap blocks hit / probed", lambda r: "%d / %d" % r["cache"]["blocks"][:2] if "blocks" in r["cache"] else "", optional=True)
        line("block memo keying (ms)", lambda r: "%.1f" % r["cache"]["blocks"][2] if "blocks" in r["cache"] else "", optional=True)
        line("inert verdicts read / partitions", lambda r: "%d / %d" % r["cache"]["verdict"][:2] if "verdict" in r["cache"] else "", optional=True)
        line("inert / live", lambda r: "%d / %d" % r["cache"]["verdict"][2:4] if "verdict" in r["cache"] else "", optional=True)
        line("verdict probe (ms)", lambda r: "%.1f" % r["cache"]["verdict"][4] if "verdict" in r["cache"] else "", optional=True)
        line("gate span (ms, telemetry)", lambda r: "" if r["gate_ms"] is None else str(r["gate_ms"]), optional=True)
        line("window partitions", lambda r: ", ".join(str(w[0]) for w in r["window"]), optional=True)
        line("window most admitted", lambda r: ", ".join(str(w[1]) for w in r["window"]), optional=True)
        line("window most charged / share", lambda r: ", ".join(f"{mib(w[2])} / {mib(w[3])}" for w in r["window"]), optional=True)
        line("resident partitions peak", lambda r: ", ".join(mib(w[4]) for w in r["window"]), optional=True)
        line("sh_base_volume", lambda r: r["cache"].get("sh_base_volume", ""))
        for kind in ("patch", "probe"):
            line(f"SH {kind} rays re-traced", lambda r, k=kind: str(r["cache"][k][0]) if k in r["cache"] else "")
            line(f"SH {kind} rays re-evaluated / of", lambda r, k=kind: "%d / %d" % r["cache"][k][1:] if k in r["cache"] else "")
            line(f"SH {kind} rays also traced", lambda r, k=kind: str(r["cache"].get(k + "_also", "")))
            line(f"SH {kind} rays served by chunk memo (re-evaluated later)",
                 lambda r, k=kind: "%d (%d)" % r["cache"][k + "_served"] if k + "_served" in r["cache"] else "", optional=True)
        for pname in ("later bounce 1", "later bounce 2", "later bounce 3", "later bounce 4", "probe gather"):
            line(f"sh_ray_chunk {pname} hit / missed",
                 lambda r, n=pname: "%d / %d" % r["cache"]["chunk"]["passes"][n]
                 if "chunk" in r["cache"] and n in r["cache"]["chunk"]["passes"] else "", optional=True)
        line("sh_ray_chunk entries written", lambda r: str(r["cache"]["chunk"]["written"]) if "chunk" in r["cache"] else "", optional=True)
        line("sh_ray_chunk keys (CPU ms, summed)", lambda r: "%.1f" % r["cache"]["chunk"]["keys_ms"] if "chunk" in r["cache"] else "", optional=True)
        line("sh_ray_chunk face sources (wall ms)", lambda r: "%.1f" % r["cache"]["chunk"]["faces_ms"] if "chunk" in r["cache"] else "", optional=True)
        line("sh_analysis", lambda r: r["cache"].get("sh_analysis", ""), optional=True)
        line("direct_sh_section", lambda r: r["cache"].get("direct_sh_section", ""), optional=True)
        for gate in ("SH base", "SH delta"):
            line(f"{gate} gate predicted peak", lambda r, g=gate: mib(r["sh_gates"].get(g)), optional=True)
        for stage in ("SH Bake", "Direct SH Bake", "Lightmap Bake"):
            line(f"peak RSS in {stage} (sampled)", lambda r, st=stage: mib(span_peak_rss(r, st)), optional=True)
        line("oversize faces cut (into sub-faces)", lambda r: "%d (%d)" % r["faces"]["cuts"][:2], optional=True)
        line("shadowmask layers re-baked with their cut group",
             lambda r: str(r["faces"]["cut_group_rebakes"]) if re.search(r"\[cache\] shadowmask layer \d+: memo", r["err"]) else "",
             optional=True)
        line("shadowmask ownership drops", lambda r: str(r["faces"]["owner_drops"]), optional=True)
        line("watertight odd spans", lambda r: "" if r["faces"]["odd_spans"] is None else str(r["faces"]["odd_spans"]), optional=True)
        line("coplanar conflicts", lambda r: str(r["faces"]["coplanar"]), optional=True)
        out.append("")
        cold = runs.get("cold")
        inv = os.path.join(label_dir, name, "cache-A.inventory")
        if cold and os.path.exists(inv):
            out += ["### Cache entries the cold build wrote, by stage", "",
                    "From cache A's inventory, matched to telemetry stage spans by write time.", "",
                    "| stage | entries | stored | raw | largest raw / stored |", "|---|---:|---:|---:|---:|"]
            for stage in ("SH Bake", "SH Analysis", "Direct SH Bake"):
                e = stage_entries(inv, cold, stage)
                if e:
                    out.append(f"| {stage} | {e[0]} | {mib(e[1])} | {mib(e[2])} | {mib(e[3])} / {mib(e[4])} |")
            out.append("")
        residuals = [r["total"] - top_sums(r)[1] for r in runs.values() if r and r["total"] is not None]
        if residuals and min(residuals) < 0:
            out += [f"**Negative residual: {min(residuals):.2f} s.**", ""]

    # Layers missed against layers changed.
    dumps = os.path.join(label_dir, name, "dumps")
    if os.path.isdir(os.path.join(dumps, "base")):
        out += ["### Layers missed vs changed", "",
                "Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. "
                "Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.", "",
                "| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |",
                "|---|---|---|---|---|---|"]
        for edit in ("light", "brush"):
            ed = os.path.join(dumps, edit)
            if not os.path.isdir(ed):
                continue
            try:
                lm = layers_changed(os.path.join(dumps, "base"), ed, "lightmap")
                mk = layers_changed(os.path.join(dumps, "base"), ed, "mask")
            except ValueError as e:
                out.append(f"| {edit} | dump unreadable: {e} | | | | |")
                continue
            r = runs.get(edit)
            missed = r["cache"]["lm_missed"] if r else []
            lm_total = r["cache"]["lm_layers"][1] if r and "lm_layers" in r["cache"] else None
            sm = r["cache"].get("sm_layers") if r else None
            lm_changed = lm["changed"] if lm else []
            unchanged = [l for l in missed if l not in lm_changed]
            out.append(
                f"| {edit} | {len(missed)} of {lm_total} ({','.join(map(str, missed)) or 'none'}) "
                f"| {len(lm_changed)} ({','.join(map(str, lm_changed)) or 'none'}; {lm['charts_changed'] if lm else 0} charts) "
                f"| {len(unchanged)} "
                f"| {(sm[1] - sm[0]) if sm else ''} of {sm[1] if sm else ''} "
                f"| {len(mk['changed']) if mk else 'n/a'} ({','.join(map(str, mk['changed'])) if mk else ''}) |"
            )
        out.append("")

    exact = read(os.path.join(label_dir, name, "exact.txt"))
    if exact:
        out += ["### Exactness (cmp)", "", "```", exact.strip(), "```", ""]

    m3 = load_run(os.path.join(runs_dir, "m3-cold"))
    if m3:
        out += ["### M3: cold Lightmap Bake CPU", ""]
        out.append(f"Total {fmt_s(m3['total'])} s, wall {fmt_s(m3['time'].get('wall'))} s, peak RSS {mib(m3['time'].get('rss'))}, "
                   f"residual {fmt_s(m3['total'] - top_sums(m3)[1]) if m3['total'] is not None else ''} s")
        out.append("")
        out += ["- " + l for l in m3_report(os.path.join(runs_dir, "m3-cold"), m3)]
        out.append("")

    raw = []
    for key, head in M1_RUNS:
        r = runs.get(key)
        if r and r["cache"]["raw"]:
            raw.append(f"{head}:")
            raw += ["  " + l for l in r["cache"]["raw"]]
    if raw:
        out += ["<details><summary>[cache] lines</summary>", "", "```", *raw, "```", "", "</details>", ""]
    return out


def main():
    label_dir = os.path.abspath(sys.argv[1])
    throttled = os.path.exists(os.path.join(label_dir, "THROTTLED"))
    out = [f"# {os.path.basename(label_dir)}", ""]
    meta = read(os.path.join(label_dir, "meta.txt"))
    if meta:
        out += ["```", meta.strip(), "```", ""]
    if throttled:
        out += ["**THROTTLED run: not a timing measurement.**", ""]
    names = sorted(
        n for n in os.listdir(label_dir)
        if os.path.isdir(os.path.join(label_dir, n, "runs"))
    )
    for name in names:
        out += map_section(label_dir, name, throttled)
    text = "\n".join(out) + "\n"
    with open(os.path.join(label_dir, "summary.md"), "w") as f:
        f.write(text)
    print(text)


if __name__ == "__main__":
    main()
