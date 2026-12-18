#!/usr/bin/env bash
# Downsample engine captures for the project documentation.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${OUT:-captures}"
mkdir -p docs/preview
for take in calm chop crossing night swell boarding race shore knockdown storm fleet orders chart; do
    case "$take" in
        storm|fleet|orders|chart) w=1472 ;;
        *) w=840 ;;
    esac
    ffmpeg -y -v error -i "$out/$take.png" -vf "scale=$w:-2:flags=lanczos" \
        -frames:v 1 -q:v 2 "docs/preview/$take.jpg"
done
if [[ -f "$out/reef-comparison.mp4" ]]; then
    ffmpeg -y -v error -ss 12.9 -i "$out/reef-comparison.mp4" \
        -vf "scale=1472:-2:flags=lanczos" -frames:v 1 -q:v 2 docs/preview/reef-comparison.jpg
fi
