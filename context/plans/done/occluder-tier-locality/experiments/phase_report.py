#!/usr/bin/env python3
"""Per-phase report on world-pose sweep records, against the study's ceilings.

  phase_report.py report --phase p2 --before REC/base --after REC/p2 [--harness DIR] [maps...]
  phase_report.py m5 --harness DIR --sweep REC/base [maps...]

`report` reads <dir>/<map>.sweep from the before and after directories, and
<dir>/<map>.los (world_poses_substrate) when both exist. Maps default to every
map with a sweep record in both. Per map and per class it prints portal tests
(uncapped walk: sum and per pose), drawn surface (uncapped walk), drawn cells,
frustum-kept triangles, drawn lightmap texels, SH clusters, drawn cells outside
the camera cell's id-51 set, step-cap trips, and the id-51 line-of-sight share.
Each map is checked against its ceiling for the phase's study variant
(p2 cf90s3, p3 cf90s3_sec, p4 cf90s3_sec_c90):

  tests per pose <= 1.25 x the variant's mean tests per pose
  drawn rise     <= max(1.25 x the variant's drawn rise over base, 5%)

Study figures: a --harness directory's summary (res/summary.tsv) first, then
summary-5a16b088.tsv, then summary.tsv (column meanings: README.md). A map or
phase with no figure is reported as such. Exits 1 on a breach or an invalid pair.

`m5` checks the sample-port guard on pre-change builds: the sweep's surface
sample count equals the harness's, and drawn surface summed over the uncapped
walk agrees with the harness's `base` row within 0.1%. Portal tests summed are
printed beside it. Python 3 standard library only.
"""
import argparse
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
VARIANT = {"p2": "cf90s3", "p3": "cf90s3_sec", "p4": "cf90s3_sec_c90"}
CLASS = {
    "showcase": "play level",
    "kit_brutalist": "play level",
    "reflection-lake-test": "vista",
    "kit_gallery_low": "vista",
    "kit_gallery_mid": "vista",
    "stress-street": "stress",
}
TESTS_MARGIN = 1.25
DRAWN_MARGIN = 1.25
DRAWN_FLOOR = 0.05
M5_TOLERANCE = 0.001

# summary.tsv columns (README.md): 4 poses, 5 skipped, 6 tests summed,
# 7 mean tests per pose, 18 merge note, 25 drawn surface, 26 sample count.
COL_POSES, COL_SKIPPED, COL_TESTS, COL_MEAN, COL_MERGE, COL_DRAWN, COL_SAMPLES = 4, 5, 6, 7, 18, 25, 26


def read_summary(path):
    """(map, variant) -> row fields; a later row wins. Merge and substrate rows are skipped."""
    rows = {}
    if not os.path.exists(path):
        return rows
    for line in open(path):
        f = line.rstrip("\n").split("\t")
        if len(f) > COL_DRAWN and f[COL_MERGE] == "-":
            rows[(f[0], f[1])] = f
    return rows


def study_sources(harness):
    sources = []
    if harness:
        for candidate in (os.path.join(harness, "res", "summary.tsv"), os.path.join(harness, "summary.tsv")):
            if os.path.exists(candidate):
                sources.append((candidate, read_summary(candidate)))
                break
    for name in ("summary-5a16b088.tsv", "summary.tsv"):
        path = os.path.join(HERE, name)
        sources.append((path, read_summary(path)))
    return sources


def study_figures(sources, m, variant):
    """Mean tests per pose and drawn rise for `variant`, with where each came from."""
    for path, rows in sources:
        row = rows.get((m, variant))
        if not row:
            continue
        base = rows.get((m, "base"))
        base_path = path
        if not base:
            base_path, base = next(((p, r[(m, "base")]) for p, r in sources if (m, "base") in r), (None, None))
        rise = None
        if base and float(base[COL_DRAWN]) > 0:
            rise = float(row[COL_DRAWN]) / float(base[COL_DRAWN]) - 1.0
        return float(row[COL_MEAN]), rise, os.path.basename(path), base_path and os.path.basename(base_path)
    return None, None, None, None


def read_sweep(path):
    """Sums over a world-pose sweep record."""
    header, rows = {}, []
    for line in open(path):
        line = line.rstrip("\n")
        if line.startswith("pose "):
            parts = line.split()
            rows.append(dict(p.split("=", 1) for p in parts[7:]))
        elif line.startswith("samples "):
            header["samples"] = dict(p.split("=", 1) for p in line[8:].split() if "=" in p)
        elif line.startswith("bake "):
            header["bake"] = line[5:]

    def total(key):
        values = [float(r[key]) for r in rows if key in r]
        return sum(values) if values else None

    walked = sum(1 for r in rows if r.get("uncapped") == "walk")
    return {
        "poses": len(rows),
        "walked": walked,
        "tests": total("uncapped_considered"),
        "drawn": total("drawn_surface"),
        "cells": total("drawn"),
        "tris": total("tris_in_frustum"),
        "texels": total("lightmap_texels"),
        "sh": total("sh_clusters"),
        "id51_out": total("id51_outside"),
        "trips": sum(1 for r in rows if r.get("path") == "step_limit"),
        "samples": header.get("samples", {}).get("count"),
        "bake": header.get("bake", "?"),
    }


def read_los(path):
    if not os.path.exists(path):
        return None
    fields = {}
    for line in open(path):
        line = line.rstrip("\n")
        if "=" in line and not line.startswith("bake "):
            k, v = line.split("=", 1)
            fields[k] = v
    return fields


def los_counts(los):
    if not los or "los_pairs" not in los:
        return None
    return int(los["los_outside_lead0"]), int(los["los_pairs"])


def pct(a, b, digits=1):
    if a is None or b is None or b == 0:
        return "n/a"
    return f"{(a / b - 1) * 100:+.{digits}f}%"


def num(v, digits=0):
    if v is None:
        return "-"
    return f"{v:,.{digits}f}"


def share(c):
    return "-" if not c or c[1] == 0 else f"{c[0] / c[1] * 100:.3f}% ({c[0]:,}/{c[1]:,})"


METRICS = [
    ("portal tests (uncapped, sum)", "tests", 0),
    ("drawn surface (uncapped)", "drawn", 0),
    ("drawn cells", "cells", 0),
    ("frustum-kept triangles", "tris", 0),
    ("drawn lightmap texels", "texels", 0),
    ("SH clusters", "sh", 0),
    ("drawn cells outside id-51", "id51_out", 0),
]


def per_pose(s):
    return None if s["tests"] is None or not s["walked"] else s["tests"] / s["walked"]


def print_block(title, b, a, lb, la):
    print(f"\n== {title}")
    print(f"  {'':34s} {'before':>18s} {'after':>18s} {'change':>8s}")
    print(f"  {'poses (walked uncapped)':34s} {b['poses']:>11,} ({b['walked']:>4,}) {a['poses']:>11,} ({a['walked']:>4,})")
    print(f"  {'portal tests per pose (uncapped)':34s} {num(per_pose(b), 1):>18s} {num(per_pose(a), 1):>18s} {pct(per_pose(a), per_pose(b)):>8s}")
    for label, key, digits in METRICS:
        print(f"  {label:34s} {num(b[key], digits):>18s} {num(a[key], digits):>18s} {pct(a[key], b[key]):>8s}")
    print(f"  {'step-cap trips':34s} {b['trips']:>18,} {a['trips']:>18,}")
    print(f"  {'id-51 line-of-sight share':34s} {share(lb):>18s} {share(la):>18s}")


def add(total, s):
    for key in ("poses", "walked", "trips"):
        total[key] = total.get(key, 0) + s[key]
    for _, key, _ in METRICS:
        if s[key] is not None:
            total[key] = (total.get(key) or 0) + s[key]
        else:
            total.setdefault(key, None)


def report(args):
    variant = VARIANT.get(args.phase)
    classes = dict(CLASS)
    for item in args.cls or []:
        m, c = item.split("=", 1)
        classes[m] = c
    maps = args.maps or sorted(
        f[:-6] for f in os.listdir(args.before)
        if f.endswith(".sweep") and os.path.exists(os.path.join(args.after, f))
    )
    sources = study_sources(args.harness)
    failed = False
    by_class = {}
    print(f"phase {args.phase}: study variant {variant or 'none (no ceiling)'}")
    for m in maps:
        b = read_sweep(os.path.join(args.before, f"{m}.sweep"))
        a = read_sweep(os.path.join(args.after, f"{m}.sweep"))
        lb = los_counts(read_los(os.path.join(args.before, f"{m}.los")))
        la = los_counts(read_los(os.path.join(args.after, f"{m}.los")))
        cls = classes.get(m, "unclassed")
        print_block(f"{m} ({cls})", b, a, lb, la)
        if b["poses"] != a["poses"] or b["samples"] != a["samples"]:
            print(f"  INVALID pair: poses {b['poses']} / {a['poses']}, samples {b['samples']} / {a['samples']}")
            failed = True
        if b["drawn"] is None or a["drawn"] is None:
            print("  no drawn surface: sweep without POSTRETRO_WORLD_POSES_SAMPLES")
        if variant:
            mean, rise, src, base_src = study_figures(sources, m, variant)
            tpp = per_pose(a)
            if mean is None:
                print(f"  ceiling: no study figure for {m} {variant}; recorded: {num(tpp, 1)} tests per pose, drawn {pct(a['drawn'], b['drawn'])}")
            else:
                ceiling = TESTS_MARGIN * mean
                ok = tpp is not None and tpp <= ceiling
                failed |= not ok
                print(f"  tests ceiling: {num(tpp, 1)} per pose against {ceiling:.1f} (1.25 x {mean:.1f}, {src}): {'ok' if ok else 'BREACH'}")
                if rise is None:
                    print(f"  drawn ceiling: no study base figure; recorded rise {pct(a['drawn'], b['drawn'])}")
                elif a["drawn"] is not None and b["drawn"]:
                    limit = max(DRAWN_MARGIN * rise, DRAWN_FLOOR)
                    ours = a["drawn"] / b["drawn"] - 1.0
                    ok = ours <= limit
                    failed |= not ok
                    print(f"  drawn ceiling: {ours * 100:+.2f}% against {limit * 100:+.2f}% (study rise {rise * 100:+.2f}%, {src} over {base_src}): {'ok' if ok else 'BREACH'}")
        tb, ta, ls = by_class.setdefault(cls, ({}, {}, [[0, 0], [0, 0], False]))
        add(tb, b)
        add(ta, a)
        for slot, c in ((0, lb), (1, la)):
            if c:
                ls[slot][0] += c[0]
                ls[slot][1] += c[1]
                ls[2] = True
    for cls, (tb, ta, ls) in sorted(by_class.items()):
        print_block(f"class {cls} (sum)", tb, ta, ls[0] if ls[2] else None, ls[1] if ls[2] else None)
    print(f"\nverdict: {'FAIL' if failed else 'within ceilings'}")
    return 1 if failed else 0


def m5(args):
    rows = study_sources(args.harness)[0][1] if args.harness else {}
    maps = args.maps or sorted(m for (m, v) in rows if v == "base")
    failed = False
    for m in maps:
        h = rows.get((m, "base"))
        path = os.path.join(args.sweep, f"{m}.sweep")
        if not h or not os.path.exists(path):
            print(f"{m}: missing {'harness base row' if not h else path}")
            failed = True
            continue
        s = read_sweep(path)
        h_samples, h_drawn, h_tests = int(h[COL_SAMPLES]), int(h[COL_DRAWN]), int(h[COL_TESTS])
        h_walked = int(h[COL_POSES]) - int(h[COL_SKIPPED])
        samples_ok = s["samples"] is not None and int(s["samples"]) == h_samples
        drawn_ok = s["drawn"] is not None and h_drawn > 0 and abs(s["drawn"] / h_drawn - 1) <= M5_TOLERANCE
        failed |= not (samples_ok and drawn_ok)
        print(f"\n== {m}")
        print(f"  surface samples   sweep {s['samples']}  harness {h_samples:,}: {'ok' if samples_ok else 'FAIL'}")
        print(f"  drawn surface     sweep {num(s['drawn'])}  harness {h_drawn:,}  {pct(s['drawn'], h_drawn, 4)}: {'ok' if drawn_ok else 'FAIL'} (within 0.1%)")
        print(f"  portal tests      sweep {num(s['tests'])}  harness {h_tests:,}  {pct(s['tests'], h_tests, 4)} (reported)")
        print(f"  poses walked      sweep {s['walked']:,}  harness {h_walked:,}")
    print(f"\nM5 verdict: {'FAIL' if failed else 'PASS'}")
    return 1 if failed else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("report")
    r.add_argument("--phase", required=True, help="base, p1, p2, p3 or p4")
    r.add_argument("--before", required=True, help="directory of the pre-change build's records")
    r.add_argument("--after", required=True, help="directory of this phase's records")
    r.add_argument("--harness", help="study harness records directory (res/summary.tsv)")
    r.add_argument("--class", dest="cls", action="append", help="map=class, overriding the plan's table")
    r.add_argument("maps", nargs="*")
    c = sub.add_parser("m5")
    c.add_argument("--harness", required=True)
    c.add_argument("--sweep", required=True, help="directory of the pre-change build's sweep records")
    c.add_argument("maps", nargs="*")
    args = parser.parse_args()
    sys.exit(report(args) if args.cmd == "report" else m5(args))


if __name__ == "__main__":
    main()
