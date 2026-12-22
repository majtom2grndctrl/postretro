# Synthetic teleport route on the showcase bake: four rooms chosen by greedy farthest-point
# from the far-point walk's poses; at each, a slow 360-degree turn for HOLD frames, then a cut.
import math, sys
src, out = sys.argv[1], sys.argv[2]
HOLD = 1200
head, poses = [], []
for line in open(src):
    t = line.split()
    if t[0] == 'pose':
        poses.append((float(t[1]), float(t[2]), float(t[3]), float(t[4]), int(t[8])))
    elif t[0] in ('postretro-camera-route', 'projection', 'bake', 'cadence_hz'):
        head.append(line.rstrip('\n'))
# one pose per cell (its first visit)
seen, cells = set(), []
for p in poses:
    if p[4] not in seen:
        seen.add(p[4]); cells.append(p)
d = lambda a, b: math.dist(a[:3], b[:3])
picks = [cells[0]]
while len(picks) < 4:
    picks.append(max(cells, key=lambda c: min(d(c, q) for q in picks)))
order = picks + [picks[0]]  # end back in the first room
lines = [head[0], 'origin recorded', f'params synthetic=teleport hold_frames={HOLD} rooms={len(picks)}'] + head[1:]
for i, (x, y, z, yaw0, cell) in enumerate(order):
    for f in range(HOLD):
        yaw = (yaw0 + 2 * math.pi * f / HOLD + math.pi) % (2 * math.pi) - math.pi
        lines.append(f'pose {x} {y} {z} {yaw} 0' + (' cut' if f == 0 and i > 0 else ''))
open(out, 'w').write('\n'.join(lines) + '\n')
for i, p in enumerate(order):
    print(f'room {i}: cell {p[4]} at ({p[0]:.1f}, {p[1]:.1f}, {p[2]:.1f})' + (f', {d(p, order[i-1]):.0f} m from the last' if i else ''))
print(len(order) * HOLD, 'poses')
