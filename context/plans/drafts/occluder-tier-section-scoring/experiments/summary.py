#!/usr/bin/env python3
"""summary.py <res dir> <base> <label>... : one row per variant; per-map test deltas, geomean, worst map."""
import sys, math, collections
res, base, *labels = sys.argv[1:]
rows = {}
for line in open(f"{res}/summary.tsv"):
    f = line.rstrip("\n").split("\t")
    rows[(f[0], f[1])] = dict(cells=int(f[2]), portals=int(f[3]), tests=int(f[6]), mx=int(f[10]), o5k=int(f[11]), o14k=int(f[12]),
        tris=int(f[15]), rescell=float(f[16]), resblk=float(f[19]), miss=int(f[22]), missp=int(f[23]), drawn=int(f[25]))
maps = sorted({m for (m, l) in rows if l == base})
short = {"stress-warren-hallway-inspection": "hallway", "stress-warren-showcase": "warren", "stress-warren-crates": "crates",
         "stress-env-volumes": "envvol", "e24-environment-test": "e24", "kit_gallery_": "kg_", "campaign-test": "campaign",
         "occlusion-test": "occl", "mover-setpiece": "mover", "stress-street": "street", "kit_brutalist": "brutalist"}
def sh(m):
    for k, v in short.items(): m = m.replace(k, v)
    return m
if not labels: labels = sorted({l for (m, l) in rows if l != base})
print(f"{'variant':22s} {'cells':>6s} {'portals':>7s} | {'tests':>7s} {'geomean':>7s} {'drawn':>6s} {'tris':>6s} {'rescell':>7s} {'resblk':>6s} | {'>5k':>5s} {'>14k':>4s} {'newmiss':>7s} | worst three maps (tests)        | maps up>2% / down>2%")
for lab in [base] + labels:
    have = [m for m in maps if (m, lab) in rows]
    if len(have) < len(maps): 
        print(f"{lab:22s} incomplete ({len(have)}/{len(maps)})"); continue
    T = lambda k, l: sum(rows[(m, l)][k] for m in maps)
    ratios = {m: rows[(m, lab)]['tests'] / max(1, rows[(m, base)]['tests']) for m in maps}
    geo = math.exp(sum(math.log(max(r, 1e-3)) for r in ratios.values()) / len(ratios))
    p = lambda k: (T(k, lab) / T(k, base) - 1) * 100
    worst = sorted(ratios.items(), key=lambda kv: -kv[1])[:3]
    newmiss = sum(max(0, rows[(m, lab)]['missp'] - rows[(m, base)]['missp']) for m in maps)
    up = sum(1 for r in ratios.values() if r > 1.02); down = sum(1 for r in ratios.values() if r < 0.98)
    print(f"{lab:22s} {T('cells', lab):6d} {T('portals', lab):7d} | {p('tests'):+6.1f}% {(geo-1)*100:+6.1f}% {p('drawn'):+5.1f}% {p('tris'):+5.1f}% {p('rescell'):+6.1f}% {p('resblk'):+5.1f}% | {T('o5k', lab):5d} {T('o14k', lab):4d} {newmiss:7d} | "
          + " ".join(f"{sh(m)} {(r-1)*100:+.0f}%" for m, r in worst).ljust(44) + f" | {up}/{down}")
