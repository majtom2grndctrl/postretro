import re, statistics as st, sys
# usage: staging.py <log>...  the staging record split for install drains
rows = []
for path in sys.argv[1:]:
    for line in open(path, encoding="utf-8", errors="replace"):
        if "lm_prof total=" not in line:
            continue
        rows.append({k: int(v) for k, v in re.findall(r"(\w+)=(\d+)", line.split("lm_prof", 1)[1])})
inst = [r for r in rows if r["upload_pairs"] > 0 and r["pool_copies"] == 0]
print(f"install-only drains: {len(inst)}")
for created in (0, 1):
    sel = [r for r in inst if (r["st_created"] > 0) == bool(created)]
    if not sel:
        print(f"  created={created}: none"); continue
    print(f"  created={created}: {len(sel)} drains")
    for k in ("record", "st_acquire", "st_map", "st_memcpy", "st_unmap", "st_cmds"):
        v = sorted(r[k] for r in sel)
        print(f"    {k:11s} median {st.median(v)/1e3:8.1f} us  max {v[-1]/1e3:8.1f}")
    for k in ("st_bytes", "st_created_bytes", "st_free", "st_free_max"):
        v = sorted(r[k] for r in sel)
        print(f"    {k:16s} median {st.median(v):>10.0f}  max {v[-1]:>10}")
print("\ninstall drains with record over 1 ms:")
for r in sorted(inst, key=lambda r: -r["record"])[:12]:
    if r["record"] < 1_000_000:
        break
    print(f"  total {r['total']/1e3:7.0f} record {r['record']/1e3:7.0f} acquire {r['st_acquire']/1e3:7.0f} map {r['st_map']/1e3:6.0f}"
          f" memcpy {r['st_memcpy']/1e3:6.0f} unmap {r['st_unmap']/1e3:6.0f} cmds {r['st_cmds']/1e3:6.0f} pairs {r['upload_pairs']}"
          f" bytes {r['st_bytes']} created {r['st_created']} ({r['st_created_bytes']}) free {r['st_free']} max_free {r['st_free_max']}")