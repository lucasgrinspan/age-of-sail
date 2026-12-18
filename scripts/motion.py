#!/usr/bin/env python3
"""Locate cuts, stalls and unusually large changes in the exported movies.

Run with no arguments to check captures/*.mp4, or pass specific recordings.
The local ratio is a cue for a closer look. Lightning is a genuine jump.
"""

import json
import os
import re
import subprocess
import sys
from fractions import Fraction
from pathlib import Path
from statistics import median


def cuts(path, fps):
    reels = {"sea-trials": "reel", "sea-trials-no-flash": "steady"}
    if path.stem not in reels:
        return set()
    manifest = path.parent / "clips" / (reels[path.stem] + ".ffconcat")
    if not manifest.exists():
        return set()
    times = set()
    elapsed = 0
    for line in manifest.read_text().splitlines():
        if line.startswith("duration "):
            elapsed += Fraction(line.split()[1])
            times.add(round(elapsed * fps))
    return times


def check(path):
    out = subprocess.check_output([
        "ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
        "stream=avg_frame_rate,nb_frames,time_base", "-of", "json", str(path),
    ])
    stream = json.loads(out)["streams"][0]
    fps = Fraction(stream["avg_frame_rate"])
    step = 1 / (fps * Fraction(stream["time_base"]))
    edits = cuts(path, fps)
    stats = subprocess.check_output([
        "ffmpeg", "-nostats", "-v", "error", "-filter_threads", "1", "-threads", "4",
        "-xerror", "-i", str(path), "-an", "-vf",
        "scale=320:180:flags=area,format=yuv420p,signalstats,"
        "metadata=mode=print:file=-:key=lavfi.signalstats.YDIF",
        "-f", "null", "-",
    ], text=True)
    pts = [int(s) for s in re.findall(r"pts:(-?\d+)", stats)]
    changes = [float(s) for s in re.findall(r"YDIF=(\S+)", stats)]
    if len(pts) != len(changes) or len(pts) != int(stream["nb_frames"]):
        raise ValueError(f"Incomplete decode of {path}")
    wrong = sum(abs(b - a - step) > 1 for a, b in zip(pts, pts[1:]))
    ratios = []
    actual = []
    for i in range(1, len(changes)):
        if i in edits:
            continue
        value = changes[i]
        baseline = median(changes[max(1, i-8):i+9])
        actual.append(value)
        ratios.append((value / max(1e-6, baseline), i))
    if not ratios:
        raise ValueError(f"Need at least two consecutive frames in {path}")
    ratio, frame = max(ratios)
    repeated = actual.count(0.0)
    print(f"{path.name:<25} {len(pts):5} frames, {wrong} timing gaps, {repeated} repeats, "
          f"median {median(actual):.2f}, max {max(actual):.2f}, "
          f"largest local jump {ratio:.2f}× at {float(frame/fps):.3f} s", flush=True)
    return len(pts)


if __name__ == "__main__":
    files = list(map(Path, sys.argv[1:])) or sorted(Path(os.getenv("OUT", "captures")).glob("*.mp4"))
    if not files:
        sys.exit("No recordings found")
    print(f"{sum(check(path) for path in files)} frames in {len(files)} recordings")
