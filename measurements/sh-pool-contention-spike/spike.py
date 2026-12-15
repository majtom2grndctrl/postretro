"""Contention spike reducer (sh-pool plan, Task 1). Not for merge.

Usage: python3 spike.py <record.json> [<baseline record.json>]

Splits unmarked route rows by whether the spike thread was building during the frame
(`drain.spike_build_us`), and compares the frame thread's own stages and the frame interval.
Row k's `interval_us` ends frame k, so a frame's interval is read from row k+1.
"""
import json
import sys


def q(values, p):
    if not values:
        return float('nan')
    values = sorted(values)
    return values[min(len(values) - 1, int(p * (len(values) - 1)))]


def ms(ns):
    return None if ns is None else ns / 1e6


def marked(row):
    return bool(row.get('changes')) or bool(row.get('gap'))


def load(path):
    record = json.load(open(path))
    rows = record['rows']
    out = []
    for i, row in enumerate(rows):
        if row.get('phase') != 'route' or not row.get('cpu_ns') or marked(row):
            continue
        nxt = rows[i + 1] if i + 1 < len(rows) else None
        cpu = row['cpu_ns']
        work = cpu.get('work') or 0
        drains = (cpu.get('render_sh_drain') or 0) + (cpu.get('lightmap_drain') or 0)
        out.append({
            'frame': row['frame'],
            'build_us': row['drain'].get('spike_build_us', 0),
            'submitted': row['drain'].get('spike_submitted', False),
            'work': ms(work),
            'outside': ms(work - drains),
            'render': ms(cpu.get('render')),
            'sh_drain': ms(cpu.get('render_sh_drain')),
            'acquire': ms(cpu.get('wait_acquire')),
            'interval': None if nxt is None or marked(nxt) or nxt.get('interval_us') is None
            else nxt['interval_us'] / 1e3,
        })
    return out


COLUMNS = ['outside', 'work', 'render', 'sh_drain', 'acquire', 'interval']


def summary(label, rows):
    print(f'{label}: {len(rows)} frames')
    for column in COLUMNS:
        values = [r[column] for r in rows if r[column] is not None]
        print('  %-9s p50 %7.3f  p90 %7.3f  p99 %7.3f  p99.9 %7.3f  max %8.3f ms' % (
            column, q(values, .5), q(values, .9), q(values, .99), q(values, .999),
            max(values) if values else float('nan')))


def main():
    rows = load(sys.argv[1])
    building = [r for r in rows if r['build_us'] > 0]
    heavy = [r for r in rows if r['work'] and r['build_us'] >= 800 * r['work']]
    idle = [r for r in rows if r['build_us'] == 0]
    submitted = [r for r in rows if r['submitted']]
    total_build = sum(r['build_us'] for r in rows) / 1e3
    print(f'record {sys.argv[1]}')
    print(f'batches submitted {len(submitted)}, build time in route frames {total_build:.0f} ms, '
          f'{total_build / max(len(submitted), 1):.2f} ms a batch')
    summary('idle (no build during the frame)', idle)
    summary('building (any build time during the frame)', building)
    summary('building through >= 80% of the frame\'s work', heavy)
    summary('frames that submitted a spike batch', submitted)
    if len(sys.argv) > 2:
        summary('baseline run (spike off)', load(sys.argv[2]))
    worst = sorted((r for r in rows if r['interval'] is not None), key=lambda r: -r['interval'])[:10]
    print('worst intervals: ' + ', '.join(
        f"f{r['frame']} {r['interval']:.1f} ms (build {r['build_us'] / 1e3:.1f}, outside {r['outside']:.1f})"
        for r in worst))


main()
