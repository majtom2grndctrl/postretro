#!/usr/bin/env python3
"""substrate.py <res dir> <base> [label...] : how each partition serves as the 'nearby' substrate."""
import sys, collections
res, base, *labels = sys.argv[1:]
K = "n placed ext50 ext95 extmax overcap same_pairs same_clear pos0 pos16 pos32 surf0 surf16 surf32 vis_pairs vis_missed entries res_secs pairs vis_secs n30 n30g n30b n30bg horizon".split()
rows = {}
for line in open(f"{res}/substrate.tsv"):
    f = line.rstrip("\n").split("\t")
    rows[(f[0], f[1])] = {k: float(v) for k, v in zip(K, f[2:])}
maps = sorted({m for (m, l) in rows if l == base})
if not labels: labels = sorted({l for (m, l) in rows if l != base})
def table(sel, title):
    print(f"\n-- {title}")
    print(f"{'variant':16s} | {'cell extent m':>17s} {'>cap':>4s} | {'same-cell':>9s} | {'lead-0 set':>21s} | {'lead-16 set':>15s} | {'lead-32':>8s} | {'id51':>15s} | {'id46 within 30 m':>26s}")
    print(f"{'':16s} | {'p50':>5s} {'p95':>5s} {'max':>5s} {'':>4s} | {'in LOS':>9s} | {'pop':>6s} {'surf':>6s} {'LOSmiss':>7s} | {'pop':>7s} {'surf':>7s} | {'surf':>8s} | {'entries':>8s} {'secs':>6s} | {'graded':>7s} {'blocked':>8s} {'horizon':>8s}")
    for lab in [base] + labels:
        if any((m, lab) not in rows for m in sel):
            print(f"{lab:16s} | incomplete"); continue
        T = lambda k, l=lab: sum(rows[(m, l)][k] for m in sel)
        rel = lambda k: "   base" if lab == base else f"{(T(k) / max(1.0, T(k, base)) - 1) * 100:+6.0f}%"
        mx = max(rows[(m, lab)]['extmax'] for m in sel)
        # extents: cell-count-free average of per-map percentiles
        a = lambda k: sum(rows[(m, lab)][k] for m in sel) / len(sel)
        print(f"{lab:16s} | {a('ext50'):5.1f} {a('ext95'):5.1f} {mx:5.1f} {int(T('overcap')):4d} | {T('same_clear') / max(1, T('same_pairs')) * 100:8.1f}% | "
              f"{rel('pos0'):>6s} {rel('surf0'):>6s} {T('vis_missed') / max(1, T('vis_pairs')) * 100:6.2f}% | {rel('pos16'):>7s} {rel('surf16'):>7s} | {rel('surf32'):>8s} | "
              f"{int(T('entries')):8d} {T('res_secs'):6.0f} | {T('n30g') / max(1, T('n30')) * 100:6.1f}% {T('n30bg') / max(1, T('n30b')) * 100:7.1f}% {a('horizon'):7.1f}m")
table(maps, f"all {len(maps)} maps")
for m in maps:
    if len(sys.argv) > 3 and '--per-map' in sys.argv: pass
for m in [m for m in ("showcase", "kit_brutalist", "kit_gallery_low", "stress-warren-hallway-inspection", "stress-street") if m in maps]:
    table([m], m)
