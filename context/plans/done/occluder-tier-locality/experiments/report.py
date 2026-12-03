#!/usr/bin/env python3
"""report.py <res dir> <base label> <label>... : per-map comparison against base."""
import sys, collections
res, base, *labels = sys.argv[1:]
rows = collections.OrderedDict()
for line in open(f"{res}/summary.tsv"):
    f = line.rstrip("\n").split("\t")
    rows[(f[0], f[1])] = dict(cells=int(f[2]), portals=int(f[3]), poses=int(f[4]), skipped=int(f[5]),
        tests=int(f[6]), mean=float(f[7]), p50=int(f[8]), p95=int(f[9]), mx=int(f[10]),
        o5k=int(f[11]), o14k=int(f[12]), acc=int(f[13]), vcells=int(f[14]), tris=int(f[15]),
        area=float(f[16]), us=float(f[17]), merge=f[18], block=float(f[19]) if len(f) > 19 else 0.0, rays=int(f[21]) if len(f) > 21 else 0, miss=int(f[22]) if len(f) > 22 else 0, missp=int(f[23]) if len(f) > 23 else 0, drawn=int(f[25]) if len(f) > 25 else 0)
maps = []
for (m, l) in rows:
    if m not in maps: maps.append(m)
def pct(a, b): return "   n/a" if b == 0 else f"{(a-b)/b*100:+6.1f}%"
for lab in [base] + labels:
    print(f"\n== {lab}" + ("" if lab == base else f"  (vs {base})"))
    print(f"{'map':34s} {'cells':>6s} {'portals':>7s} {'tests/pose':>10s} {'p95':>6s} {'max':>6s} {'>5k':>5s} {'>14k':>5s} {'us':>7s} | {'tests':>7s} {'tris':>7s} {'drawn':>7s} {'rescell':>8s} {'resblk':>7s} {'skip':>4s} {'missrays':>8s} {'missposes':>9s}")
    tot = collections.Counter()
    for m in maps:
        r, b = rows.get((m, lab)), rows.get((m, base))
        if not r: continue
        d = "" if lab == base or not b else f"{pct(r['tests'], b['tests'])} {pct(r['tris'], b['tris'])} {pct(r['drawn'], b['drawn'])}  {pct(r['area'], b['area'])} {pct(r['block'], b['block'])}"
        print(f"{m:34s} {r['cells']:6d} {r['portals']:7d} {r['mean']:10.1f} {r['p95']:6d} {r['mx']:6d} {r['o5k']:5d} {r['o14k']:5d} {r['us']:7.1f} | {d} {r['skipped']:4d} {r['miss']:8d} {r['missp']:9d}")
        if b:
            for k in ('tests', 'tris', 'area', 'block', 'drawn', 'cells', 'portals'):
                tot[k] += r[k]; tot['b' + k] += b[k]
    if lab != base and tot['btests']:
        print(f"{'ALL (sum)':34s} {tot['cells']:6d} {tot['portals']:7d} {'':10s} {'':6s} {'':6s} {'':5s} {'':5s} {'':7s} | {pct(tot['tests'], tot['btests'])} {pct(tot['tris'], tot['btris'])} {pct(tot['drawn'], tot['bdrawn'])}  {pct(tot['area'], tot['barea'])} {pct(tot['block'], tot['bblock'])}")
