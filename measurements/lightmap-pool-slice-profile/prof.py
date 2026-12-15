import re, statistics as st, sys
# usage: prof.py <log>...  per-phase cost of slice drains (pool_copies>0, no uploads) and install drains
F = ["total", "pre", "model", "copies", "uploads", "table", "record", "finish", "submit",
     "regions", "table_writes", "upload_pairs", "pool_copies"]
rows = []
for path in sys.argv[1:]:
    for line in open(path, encoding="utf-8", errors="replace"):
        if "lm_prof total=" not in line:
            continue
        d = dict(re.findall(r"(\w+)=(\d+)", line.split("lm_prof", 1)[1]))
        rows.append({k: int(d[k]) for k in F})

def show(name, sel):
    if not sel:
        print(name, "none"); return
    print(f"\n{name}: {len(sel)} drains")
    for k in F:
        v = [r[k] for r in sel]
        if k in ("regions", "table_writes", "upload_pairs", "pool_copies"):
            print(f"  {k:13s} median {st.median(v):8.0f}  max {max(v):8.0f}")
        else:
            q = sorted(v)
            p99 = q[min(len(q) - 1, int(len(q) * 0.99))]
            print(f"  {k:13s} median {st.median(v)/1e3:8.1f} us  p99 {p99/1e3:8.1f}  max {max(v)/1e3:8.1f}")

full = [r for r in rows if r["pool_copies"] == 256 and r["upload_pairs"] == 0]
show("full slice drains (256 copies, no uploads)", full)
if full:
    c = st.median([r["pool_copies"] for r in full]); g = st.median([r["regions"] for r in full])
    print(f"  per copy (median): total {st.median([r['total'] for r in full])/c/1e3:.2f} us,"
          f" model {st.median([r['model'] for r in full])/c/1e3:.2f}, copies {st.median([r['copies'] for r in full])/c/1e3:.2f}"
          f" ({st.median([r['copies'] for r in full])/g/1e3:.2f} per region), table {st.median([r['table'] for r in full])/c/1e3:.2f},"
          f" record {st.median([r['record'] for r in full])/c/1e3:.2f}, finish {st.median([r['finish'] for r in full])/c/1e3:.2f},"
          f" submit {st.median([r['submit'] for r in full])/c/1e3:.2f}")
show("install-only drains", [r for r in rows if r["pool_copies"] == 0 and r["upload_pairs"] > 0])
