"""Make input files and time-aligned text for scripts/compare.sh."""

import csv
import json
import sys
from pathlib import Path

TAKES = ("58", "60", "full")
HZ = 60
START, END = 54, 76
IVORY, MINT, GOLD, DIM = "ECF6FE", "D2F490", "7ECCF3", "C6CFC4"  # ASS uses BGR.


def orders(folder):
    for name in TAKES:
        voyage = json.loads(Path("trials/knockdown.json").read_text())
        assert voyage["hz"] == HZ and voyage["ticks"] >= HZ * END
        if name != "full":
            voyage["log"]["orders"].append(
                {"tick": int(name) * HZ, "ship": 0, "order": {"Canvas": 0.35}}
            )
        (folder / f"{name}.json").write_text(json.dumps(voyage, indent=2) + "\n")


def measurements(folder, name):
    with (folder / f"{name}.csv").open() as file:
        peak = 0.0
        for i, row in enumerate(csv.DictReader(file)):
            assert i == int(row["tick"])
            tilt = float(row["tilt_deg"])
            peak = max(peak, tilt)
            if START * HZ <= i < END * HZ and i % (HZ // 10) == 0:
                yield float(row["canvas_pct"]), float(row["wet_sail_m2"]), tilt, peak


# Coordinates are for the combined 1920 x 1080 frame. Keep readings
# outside the view of the rail and mast even when the cutter rolls.
HEADER = """[Script Info]
ScriptType: v4.00+
PlayResX: 1920
PlayResY: 1080
ScaledBorderAndShadow: yes
YCbCr Matrix: TV.709
[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Base,Ubuntu,28,&H00FFFFFF,&H00FFFFFF,&H70231906,&H90231906,0,0,0,0,100,100,0,0,1,0,0,5,0,0,0,1
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text"""


def captions(folder):
    lines = [HEADER]
    length = (END - START) * 10

    def stamp(tenths):
        return f"0:00:{tenths // 10:02d}.{tenths % 10}0"

    def label(x, y, size, text, color=IVORY, start=0, stop=length, tags=""):
        style = rf"{{\pos({x},{y})\fs{size}\c&H{color}&{tags}}}"
        lines.append(f"Dialogue: 0,{stamp(start)},{stamp(stop)},Base,,0,0,0,,{style}{text}")

    label(38, 40, 24, "F8    /    THE KNOCKDOWN", GOLD, tags=r"\an4\fsp2")
    label(960, 39, 51, "Two seconds to reef", tags=r"\fnLiberation Serif")
    for tick in range(length):
        label(1880, 39, 35, f"{START + tick / 10:.1f} s", MINT, tick, tick + 1, r"\an6")

    for col, name in enumerate(TAKES):
        x = 640 * col
        heading = "Full sail" if name == "full" else f"Reef at {name} s"
        order = length if name == "full" else (int(name) - START) * 10
        font = r"\fnLiberation Serif\bord2\shad1"
        label(x + 320, 134, 51, heading, IVORY, 0, order, font)
        if order < length:
            label(x + 320, 134, 51, heading, MINT, order, length, font)
        centers = [x + offset for offset in (85, 240, 400, 555)]
        for p, title in zip(centers, ("SAIL SET", "WET SAIL", "MAST TILT", "PEAK TILT")):
            label(p, 1006, 20, title, DIM, tags=r"\fsp1.5")
        samples = list(measurements(folder, name))
        assert len(samples) == length
        for tick, (area, wet, tilt, peak) in enumerate(samples):
            fields = (
                (f"{area:.0f}%", MINT if tick >= order else IVORY),
                (f"{wet:.0f} m²", GOLD if wet >= 0.5 else IVORY),
                (f"{tilt:.0f}°", IVORY),
                (f"{peak:.0f}°", GOLD),
            )
            for p, (value, color) in zip(centers, fields):
                label(p, 1047, 38, value, color, tick, tick + 1)
    (folder / "readings.ass").write_text("\n".join(lines) + "\n", encoding="utf-8")


if __name__ == "__main__":
    {"readings": captions, "orders": orders}[sys.argv[1]](Path(sys.argv[2]))
