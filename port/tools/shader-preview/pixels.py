#!/usr/bin/env python3
"""Count exact RGB matches in the frozen-frame shader audit."""
import json
import sys
from pathlib import Path

import numpy as np
from PIL import Image

root = Path(sys.argv[1])


def load(name):
    return np.asarray(Image.open(root / (name + '.png')).convert('RGB'))


reference = load('off')
height, width, _ = reference.shape
# Survival/creative hotbar and the crosshair are drawn after the world.
hud = np.zeros((height, width), dtype=bool)
hud[-55:, max(0, width//2-190):width//2+190] = True
hud[max(0, height//2-12):height//2+12, max(0, width//2-12):width//2+12] = True
world = ~hud
target = np.array([209, 10, 181])
# Bright, neutral opaque glyph pixels in the hotbar strip. The broad HUD
# rectangle also contains transparent pixels, which should show the world.
hotbar = hud.copy()
hotbar[:-55] = False
channels = reference.astype(np.int16)
anchors = hotbar & (channels.min(axis=-1) > 220) & (np.ptp(channels, axis=-1) < 5)
rows = {}
for name in ['off', 'on', 'invalid-zip', 'compile-error', 'gradient', 'cancelled', 'copy', 'off-return']:
    if not (root / (name + '.png')).exists():
        continue
    frame = load(name)
    equal = np.all(frame == reference, axis=2)
    hit = np.all(frame == target, axis=2)
    colors, counts = np.unique(frame[world], axis=0, return_counts=True)
    most = counts.argmax()
    rows[name] = dict(world_pixels=int(world.sum()), target_world=int(hit[world].sum()),
                      target_full=int(hit.sum()), target_world_ratio=float(hit[world].mean()),
                      hud_pixels=int(hud.sum()), hud_equal=int(equal[hud].sum()),
                      opaque_hud_pixels=int(anchors.sum()), opaque_hud_equal=int(equal[anchors].sum()),
                      reference_equal=int(equal.sum()), strongest_world_rgb=colors[most].tolist(),
                      strongest_world_count=int(counts[most]))
gradient = load('gradient')
probes = [gradient[height//4, width//part].tolist() for part in (8, 4, 2)]
checks = {
    'fixed_covers_world': rows['on']['target_world_ratio'] >= .8,
    'opaque_hud_preserved': bool(anchors.any()) and all(row['opaque_hud_equal'] == int(anchors.sum()) for row in rows.values()),
    'off_restores_target_and_hud': all(rows['off-return'][key] == rows['off'][key] for key in ('target_full', 'hud_equal')),
    'errors_keep_fixed_visible': all(rows[name]['target_world_ratio'] >= .8 for name in ('invalid-zip', 'compile-error')),
    'cancel_restores_fixed': rows['cancelled']['target_world_ratio'] >= .8,
    'gradient_increases_red': probes[0][0] < probes[1][0] < probes[2][0],
    'copy_matches_reference': rows['copy']['reference_equal'] / (width * height) >= .95,
}
print(json.dumps(dict(width=width, height=height, target=target.tolist(), frames=rows,
                      gradient_probes=probes, checks=checks), indent=2))
raise SystemExit(0 if all(checks.values()) else 1)
