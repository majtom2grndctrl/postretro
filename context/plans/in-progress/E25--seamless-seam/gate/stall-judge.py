#!/usr/bin/env python3
"""What late frames waited for, and AC 12's restated rule.

usage: stall-judge.py [--late MS] <report.jsonl>...

A report is what `--play-input-report` wrote: a line a frame, and a line of
`"kind": "call"` for each GPU call of 1 ms or more made off the frame thread and
for each mark (a load's dispatch, a left level's freeing). Every figure pools the
reports given, but no frame is compared with another report's by time.

Late frames. A frame is late when its picture reached the display's queue more
than --late ms (19.5) after the one before. Its lateness is put down to whichever
part of it ran furthest past that part's median among frames on time: the
acquire, the present, or the frame's own work.

Overlap. A call overlaps a frame when it ran while the frame waited, in the
acquire or in the present. The same is counted for the frames on time, and
`expected` is how many late frames the call would overlap by chance: the on-time
share for each kind of frame, times the late frames of that kind. `first` counts
the late frames where the call had begun before the wait it overlaps did. One that
began later cannot have started that wait, and may have been held up with it.

The rule (index.md, AC 12's frame budget). Crossing: the swap frame to the
stepper's last. Approach: the load's first frame to the last before the swap;
`at work` is the part of it before the level is held, which a long hold would
hide. Steady play is every frame more than 10 after a crossing, with no load or
with the next level held ready: a held frame counts in both. A limit is the
larger of 16.7 ms and the 99th percentile of steady play in the level left. A
six-frame window counts for the crossing when it touches one, and for an approach
when it lies in it.
"""
import argparse
import json
import math
from collections import Counter, defaultdict

REFRESH = 1000 / 60
BUDGET = 16.7
LONGEST = 25.0
MISS = REFRESH + 3
AFTER = 10
SIX = 6
CROSSING = ("swap", "stepper", "last_stepper")
CALM = ("ordinary", "held")
PARTS = ("acquire", "present", "work")


def read(path):
    """A report's frames, in order, and its calls."""
    with open(path, encoding="utf-8") as text:
        lines = [json.loads(line) for line in text if line.strip()]
    calls = [line for line in lines if line["kind"] == "call"]
    frames = [line for line in lines if line["kind"] != "call"]
    if [row["frame"] for row in frames] != list(range(len(frames))):
        raise SystemExit(f"{path}: a frame is missing or told twice")
    if frames and "acquire_ms" not in frames[0]:
        raise SystemExit(f"{path}: an old record, which does not tell the two waits apart")
    for row in frames:
        row["level"] = row["level"].split("/")[-1].removesuffix(".prl")
    return frames, calls


def at(values, share):
    """The value `share` of them are at or under."""
    return sorted(values)[max(0, math.ceil(share * len(values)) - 1)]


def median(values):
    return at(values, 0.5) if values else 0.0


def present(rows, key):
    return [row[key] for row in rows if row[key] is not None]


# --- What late frames waited for --------------------------------------------

def is_timed(row):
    return row["interval_ms"] is not None and row["work_ms"] is not None


def usual_parts(on_time):
    return {part: median(present(on_time, f"{part}_ms")) for part in PARTS}


def blame(row, usual):
    """The part of a late frame that ran furthest past its usual time."""
    return max(PARTS, key=lambda part: (row[f"{part}_ms"] or 0.0) - usual[part])


def waits(row):
    """The frame's waits, as (start, end) on the record's clock."""
    spans = ((row[f"{part}_at_ms"], row[f"{part}_ms"]) for part in ("acquire", "present"))
    return [(start, start + time) for start, time in spans if start is not None]


def overlapping(row, calls):
    """Each call source that ran in one of the frame's waits, and whether one of
    its calls had begun before that wait did."""
    found = {}
    for start, end in waits(row):
        for call in calls:
            if call["start_ms"] < end and call["end_ms"] > start:
                source = (call["thread"], call["what"], call["site"])
                found[source] = found.get(source, False) or call["start_ms"] < start
    return found


def overlaps(reports):
    """For every timed frame: its row, and what overlapped it."""
    told = []
    for frames, calls in reports:
        calls = sorted(calls, key=lambda call: call["start_ms"])
        longest = max((call["end_ms"] - call["start_ms"] for call in calls), default=0.0)
        first = 0
        for row in filter(is_timed, frames):
            spans = waits(row)
            if not spans:
                told.append((row, {}))
                continue
            start, end = min(span[0] for span in spans), max(span[1] for span in spans)
            while first < len(calls) and calls[first]["start_ms"] + longest < start:
                first += 1
            near = []
            for call in calls[first:]:
                if call["start_ms"] >= end:
                    break
                near.append(call)
            told.append((row, overlapping(row, near)))
    return told


def expected(late, on_time, hits):
    """Late frames `hits` would overlap by chance, kind by kind. `None` where a
    kind has no frame on time to compare with."""
    total = 0.0
    for kind, count in Counter(row["kind"] for row, _ in late).items():
        same = [found for row, found in on_time if row["kind"] == kind]
        if not same:
            return None
        total += count * sum(map(hits, same)) / len(same)
    return total


def judge_stalls(reports, limit):
    told = overlaps(reports)
    late = [(row, found) for row, found in told if row["interval_ms"] > limit]
    on_time = [(row, found) for row, found in told if row["interval_ms"] <= limit]
    usual = usual_parts([row for row, _ in on_time])
    blamed = Counter(blame(row, usual) for row, _ in late)
    return {
        "late": late,
        "on_time": on_time,
        "usual": usual,
        "blamed": blamed,
        "sources": sorted({source for _, found in told for source in found}),
    }


def share(count, whole):
    return f"{count:>5} of {whole:<6}{100 * count / whole if whole else 0:5.1f}%"


def tell_stalls(reports, limit):
    stalls = judge_stalls(reports, limit)
    late, on_time, usual = stalls["late"], stalls["on_time"], stalls["usual"]
    print(f"late frames, over {limit} ms from the picture before: "
          f"{len(late)} of {len(late) + len(on_time)}")
    print("  usual, ms: " + ", ".join(f"{part} {usual[part]:.1f}" for part in PARTS))
    if not late:
        return
    print("  lateness in: " + ", ".join(
        f"{part} {stalls['blamed'][part]}" for part in PARTS))
    kinds, all_kinds = Counter(row["kind"] for row, _ in late), Counter(
        row["kind"] for row, _ in late + on_time)
    print("  by kind: " + ", ".join(
        f"{kind} {count} of {all_kinds[kind]}" for kind, count in kinds.most_common()))

    print("\ncalls that ran while a frame waited")
    print(f"  {'late':>14}{'':7} {'on time':>14}{'':7}{'expected':>9}{'first':>7}")

    def line(name, hits):
        by_chance = expected(late, on_time, hits)
        by_chance = "?" if by_chance is None else f"{by_chance:.1f}"
        found = sum(hits(found) for _, found in late)
        begun = sum(hits(found) and any(
            before for source, before in found.items() if hits({source: before}))
            for _, found in late)
        print(f"  {share(found, len(late))}  "
              f"{share(sum(hits(found) for _, found in on_time), len(on_time))}"
              f"{by_chance:>7}{begun:>7}  {name}")

    line("any call", bool)
    for source in stalls["sources"]:
        thread, what, site = source
        line(f"{thread}: {what} at {site}", lambda found, source=source: source in found)
    if not stalls["sources"]:
        print("  no call was told while any frame waited")


# --- The frame budget --------------------------------------------------------

def phases(frames):
    """Splits a report into steady frames by level, and each crossing with its
    approach. An approach the report joined under way is told as `None`."""
    steady, crossings = defaultdict(list), []
    since = AFTER + 1
    for place, row in enumerate(frames):
        if row["kind"] in CROSSING:
            since = 0
            if row["kind"] == "swap":
                crossings.append([place, place])
            elif crossings:
                crossings[-1][1] = place
            continue
        since += 1
        if since > AFTER and row["kind"] in CALM:
            steady[row["level"]].append(place)
    told = []
    for swap, last in crossings:
        first = swap
        while first and frames[first - 1]["load"] and frames[first - 1]["kind"] not in CROSSING:
            first -= 1
        approach = (first, swap - 1) if first else None
        left = frames[swap - 1]["level"] if swap else None
        told.append(((left, frames[swap]["level"]), (swap, last), approach))
    return steady, told


def windows(frames, first, last, inside):
    """Every six frames in a row that lie in `first..=last`, or that touch it,
    each as the averages of its readings and of the least they can be."""
    starts = range(first, last - SIX + 2) if inside else range(first - SIX + 1, last + 1)
    found = []
    for start in starts:
        rows = frames[start:start + SIX] if start >= 0 else []
        times = present(rows, "gpu_ms")
        if len(times) == SIX:
            least = [row.get("gpu_least_ms", row["gpu_ms"]) for row in rows]
            found.append((sum(times) / SIX, sum(least) / SIX))
    return found


def steady_limits(reports):
    """By level: the CPU limit and the six-frame GPU limit."""
    cpu, gpu = defaultdict(list), defaultdict(list)
    for frames, _ in reports:
        for level, places in phases(frames)[0].items():
            cpu[level] += present([frames[place] for place in places], "work_ms")
            run = [places[0]]
            for place in places[1:] + [None]:
                if place is not None and place == run[-1] + 1:
                    run.append(place)
                    continue
                gpu[level] += [read for read, _ in windows(frames, run[0], run[-1], True)]
                run = [place]
    return {level: (
        max(BUDGET, at(cpu[level], 0.99)) if cpu[level] else BUDGET,
        max(BUDGET, at(gpu[level], 0.99)) if gpu[level] else BUDGET,
    ) for level in set(cpu) | set(gpu)}


def judge_budget(reports):
    """`(way, part)` to its frames, windows and what they broke."""
    limits = steady_limits(reports)
    parts = defaultdict(lambda: {"count": 0, "rows": [], "windows": []})
    joined = Counter()
    for frames, _ in reports:
        for way, crossing, approach in phases(frames)[1]:
            def take(name, first, last, inside):
                part = parts[(way, name)]
                part["count"] += 1
                part["rows"] += frames[first:last + 1]
                part["windows"] += windows(frames, first, last, inside)
            take("crossing", *crossing, inside=False)
            if approach is None:
                joined[way] += 1
            elif approach[0] <= approach[1]:
                take("approach", *approach, inside=True)
                held = [place for place in range(approach[0], approach[1] + 1)
                        if frames[place]["load"] == "held"]
                if not held or held[0] > approach[0]:
                    take("approach, at work", approach[0],
                         held[0] - 1 if held else approach[1], inside=True)
    for (way, _), part in parts.items():
        cpu, gpu = limits.get(way[0], (BUDGET, BUDGET))
        intervals = present(part["rows"], "interval_ms")
        part.update(
            limits=(cpu, gpu),
            cpu_over=sum(ms > cpu for ms in present(part["rows"], "work_ms")),
            too_long=sum(ms > LONGEST for ms in intervals),
            missed=sum(ms > MISS for ms in intervals),
            intervals=len(intervals),
            gpu_over=sum(read > gpu for read, _ in part["windows"]),
            gpu_surely=sum(least > gpu for _, least in part["windows"]),
        )
        part["failed"] = [name for name, failed in (
            ("CPU", part["cpu_over"]),
            ("longest interval", part["too_long"]),
            ("late frames", part["missed"] * 100 > part["intervals"]),
            ("GPU", part["gpu_over"]),
        ) if failed]
    return parts, joined


def tell_budget(reports):
    parts, joined = judge_budget(reports)
    print("\nAC 12's frame budget")
    for (way, name), part in sorted(parts.items(), key=lambda part: (part[0][0], part[0][1])):
        cpu, gpu = part["limits"]
        rows = part["rows"]
        worst = lambda key: max(present(rows, key), default=float("nan"))
        reads = [read for read, _ in part["windows"]]
        verdict = "PASS" if not part["failed"] else "MISS: " + ", ".join(part["failed"])
        if not reads:
            verdict += " (GPU not judged: no six timed frames in a row)"
        print(f"\n  {way[0]} -> {way[1]}, {name}: {verdict}")
        print(f"    {part['count']} of them, {len(rows)} frames")
        print(f"    CPU work over {cpu:.1f} ms: {part['cpu_over']}, worst {worst('work_ms'):.1f}")
        print(f"    intervals over {LONGEST:.0f} ms: {part['too_long']}, "
              f"worst {worst('interval_ms'):.1f}")
        print(f"    intervals over {MISS:.1f} ms: "
              f"{share(part['missed'], part['intervals']).strip()}, at most 1.0% allowed")
        if reads:
            print(f"    GPU, six frames' average over {gpu:.1f} ms: {part['gpu_over']} of "
                  f"{len(reads)}, worst {max(reads):.1f}")
            unsure = part["gpu_over"] - part["gpu_surely"]
            if unsure:
                print(f"      {unsure} of them may be under it: the clock read them late")
        print(f"    one frame's GPU, not judged: worst {worst('gpu_ms'):.1f}")
    for way, count in sorted(joined.items()):
        print(f"\n  {way[0]} -> {way[1]}: {count} approach(es) were under way as the record "
              "began, and are not judged")
    if not parts:
        print("  no crossing in these reports")


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--late", type=float, default=19.5)
    parser.add_argument("reports", nargs="+")
    args = parser.parse_args()
    reports = [read(path) for path in args.reports]
    for path, (frames, calls) in zip(args.reports, reports):
        doubted = sum("gpu_late_ms" in row for row in frames)
        print(f"{path}: {len(frames)} frames, {len(calls)} calls, "
              f"{doubted} GPU readings in doubt")
    print()
    tell_stalls(reports, args.late)
    tell_budget(reports)


if __name__ == "__main__":
    main()
