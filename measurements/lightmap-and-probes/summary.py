"""One line per run from `stages` JSON, then medians over a route's repeats.
Usage: summary.py <runs dir>"""
import glob, json, os, re, statistics, sys
rows = {}
for path in sorted(glob.glob(os.path.join(sys.argv[1], "*.stages.json"))):
    s = json.load(open(path)); v = s["streaming_steps"]; b = s["sh_waiting_budget"]
    rec = json.load(open(path.replace(".stages.json", ".playback.json")))
    route = [r for r in rec["rows"] if r["phase"] == "route"]
    holds, run = [], 0
    for r in route:
        if r["drain"]["lightmap_held"]: run += 1
        elif run: holds.append(run); run = 0
    if run: holds.append(run)
    ms = lambda x: None if x is None else x / 1e6
    stage = {x["stage"]: x["worst"]["stage_ns"] for x in s["stages"] if x["worst"]}
    p99 = lambda k: ms(sorted(r["cpu_ns"].get(k) or 0 for r in route)[int(len(route) * .99)])
    over = b["drains_over_cpu_ceiling"]; bud = b["budget"] or {}; late = b["lateness"] or {}
    out = {"lm max": ms(stage.get("lightmap_drain")), "lm p99": p99("lightmap_drain"),
           "fixed max": ms((v["lightmap_fixed_ns"] or {}).get("max")),
           "steps max": ms((v["lightmap_budgeted_ns"] or {}).get("max")),
           "steps p99": ms((v["lightmap_budgeted_ns"] or {}).get("p99")),
           "lm>3": v["lightmap_over_share"]["over"],
           "probe max": ms(stage.get("probe_drain")), "sh max": ms(stage.get("render_sh_drain")),
           "sum max": s["summed_worst"]["cpu_ns"]["worst"]["sum"] / 1e6, "sum>4": over["over"],
           "holds": len(holds), "hold max": max(holds, default=0),
           "late lm": v["late_block_frames"]["total"], "waiters": v["installs"]["lightmap_waiters"]["max"],
           "sh wait": (bud.get("longest_wait_while_mandatory") or {}).get("value"),
           "sh late run": (late.get("longest_run") or {}).get("frames", 0),
           "sh peak": ms((bud.get("peak") or {}).get("value")),
           "sh stops": sum((v["sh_ceiling_stops"] or {}).values()),
           "cold": sum(1 for r in route if r["drain"]["cold_lightmap"])}
    rows[os.path.basename(path)[:-len(".stages.json")]] = out
keys = list(next(iter(rows.values())))
fmt = lambda x: "-" if x is None else f"{x:.2f}" if isinstance(x, float) else str(x)
print("| run | " + " | ".join(keys) + " |"); print("|" + "---|" * (len(keys) + 1))
groups = {}
for name, r in rows.items():
    print(f"| {name} | " + " | ".join(fmt(r[k]) for k in keys) + " |")
    groups.setdefault(re.sub(r"-\d+$", "", name), []).append(r)
for name, rs in groups.items():
    med = {k: (statistics.median(v) if (v := [r[k] for r in rs if r[k] is not None]) else None) for k in keys}
    print(f"| **{name}** median of {len(rs)} | " + " | ".join(fmt(med[k]) for k in keys) + " |")
