"""Exit 1 unless a playback record is a valid measurement: complete, settled,
CPU-timed, on the expected surface, and with no marked or slow-regime rows."""
import json, statistics, sys
rec = json.load(open(sys.argv[1])); h = rec["header"]; why = []
if h["outcome"] != "complete": why.append(f"outcome {h['outcome']}: {h['abort_reason']}")
if h["settle"] != "settled": why.append(f"settle {h['settle']}")
if h["cpu_timing"]["state"] != "enabled": why.append("no CPU timing")
if h["machine"]["surface_extent"] != [2560, 1440]: why.append(f"surface {h['machine']['surface_extent']}")
route = [r for r in rec["rows"] if r["phase"] == "route"]
marked = [r for r in route if r["changes"] or r["gap"]]
if marked: why.append(f"{len(marked)} marked rows from frame {marked[0]['frame']}")
median = statistics.median(r["interval_us"] for r in route if r["interval_us"]) / 1000
if median > 40: why.append(f"median interval {median:.1f} ms: slow GPU regime")
print(f"  {len(route)} rows, median interval {median:.2f} ms" + ("" if not why else "; " + "; ".join(why)))
sys.exit(bool(why))
