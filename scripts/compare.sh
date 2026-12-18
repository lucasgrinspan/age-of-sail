#!/usr/bin/env bash
# Compare three ordinary voyages at the same fixed ticks. Python handles
# the JSON orders and text readouts. FFmpeg assembles the engine movies.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${OUT:-captures}"
mkdir -p "$out/comparison"
app="${CARGO_TARGET_DIR:-target}/release/age-of-sail"
cargo build --release
python3 scripts/comparison.py orders "$out/comparison"
for pass in 58 60 full; do
    take="$out/comparison/$pass"
    "$app" --replay "$take.json" --duration 100 --telemetry "$take.csv"
    "$app" --replay "$take.json" --time 54 --duration 22 --fps 60 --size 640x900 \
        --no-flash --camera survey --orbit -68 --zoom 1.16 --elevation -8 --clip "$take.mp4"
done
python3 scripts/comparison.py readings "$out/comparison"
cd "$out/comparison"
# Sound from the full-sail pass preserves directional cues without
# mixing the same wave three times. The readouts update at 10 Hz.
ffmpeg -y -v error -i 58.mp4 -i 60.mp4 -i full.mp4 \
    -filter_complex '[0:v][1:v][2:v]hstack=inputs=3,pad=1920:1080:0:80:color=0x061923,
        drawbox=x=638:y=80:w=4:h=1000:c=0x05161f:t=fill,
        drawbox=x=1278:y=80:w=4:h=1000:c=0x05161f:t=fill,
        drawbox=x=0:y=78:w=1920:h=2:c=0xe2b969:t=fill,
        ass=readings.ass[v]' \
    -map '[v]' -map 2:a -af 'volume=6dB,afade=in:d=0.15,afade=out:st=21.6:d=0.4' \
    -c:v libx264 -preset fast -crf 16 -pix_fmt yuv420p -c:a aac -b:a 224k \
    -movflags +faststart ../reef-comparison.mp4
echo "Wrote ../reef-comparison.mp4"
