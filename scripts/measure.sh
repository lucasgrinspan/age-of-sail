#!/usr/bin/env bash
# Usage: scripts/measure.sh fleet > fleet.txt
#        scripts/measure.sh render > frames.txt
#        scripts/measure.sh scale > scale.txt
# Timings are elapsed wall time. Run on an otherwise idle machine.
set -euo pipefail
cd "$(dirname "$0")/.."
release="${CARGO_TARGET_DIR:-target}/release"

trial() {
    echo "Trial $* --wakes --wind-shadows --deck-water"
    "$release/examples/fleet" "$@" --wakes --wind-shadows --deck-water
}

frames() {
    echo "Run $* --hud --benchmark 600"
    "$release/age-of-sail" "$@" --hud --benchmark 600
}

case "${1:-}" in
    fleet)
        cargo build --release -p passage --example fleet
        trial 512 360 fleet 42
        trial 128 180 storm 42
        trial 512 180 squall 42
        trial 512 300 storm 42
        trial 256 180 swell 42
        trial 128 180 calm 42
        trial 128 180 fleet 42 --crossing
        trial 128 300 storm 7
        trial 128 300 storm 2169
        trial 128 300 storm 99
        trial 256 180 squall 7
        trial 512 600 fleet 7
        trial 512 180 storm 7
        trial 512 180 fleet 42 --crossing
        ;;
    render)
        cargo build --release
        for sea in calm chop swell storm night crossing lee fleet; do
            frames -s "$sea" --size 1920x1080
        done
        frames -s race --chart --demo --size 1920x1080
        frames -s race --course 334 --time 40 --orbit 56 --size 1920x1080
        frames -s storm --camera bow --time 27 --elevation 24 --orbit -47 --zoom 1.12 --size 1920x1080
        frames -s fleet --size 1920x1080 --fleet 512
        frames -s fleet --size 1920x1080 --fleet 512 --wake-physics false --wind-shadows false --deck-water false
        frames -s fleet --size 1920x1080 --fleet 512 --camera survey --zoom 2.9
        frames -s storm --size 1920x1080 --fleet 512
        frames -s storm --size 2560x1440
        frames -s storm --size 3840x2160
        frames -s storm --camera beam --time 25 --orbit -203 --pan 2.3 --zoom 0.89 --no-flash --size 3840x2160
        ;;
    scale)
        cargo build --release -p passage --example fleet
        cargo build --release
        trial 1024 75 fleet 12
        trial 2048 85 fleet 42 --crossing
        trial 4096 115 fleet 73
        for n in 1024 2048 4096; do
            frames -s fleet --size 1920x1080 --fleet "$n"
        done
        frames -s fleet --size 1920x1080 --fleet 4096 --camera survey --zoom 3.1 --elevation -18
        ;;
    *)
        echo "Usage: $0 fleet | render | scale" >&2
        exit 2
        ;;
esac
