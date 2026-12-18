#!/usr/bin/env bash
# Render stills. OUT and SIZE can be overridden.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${OUT:-captures}"
size="${SIZE:-2560x1440}"
cargo build --release
app="${CARGO_TARGET_DIR:-target}/release/age-of-sail"
mkdir -p "$out"
still() {
    local name=$1 sea=$2 time=$3
    shift 3
    local -a launch=(-s "$sea")
    if [[ "$sea" == *.json ]]; then launch=(--replay "$sea"); fi
    "$app" "${launch[@]}" --size "$size" --time "$time" "$@" --capture "$out/$name.png"
}

still calm      calm      11
still chop      chop      14
still swell     swell     12
still meridian  swell     40.85 --demo --camera beam --orbit -166
still sunward   swell     22.9 --camera beam --orbit -159 --pan 1.2 --zoom 0.84 --elevation -3
still breakers  storm     44.8 --camera beam --orbit -102 --zoom 0.90 --no-flash
still storm     storm     23.1 --camera beam --orbit -158 --zoom 0.85
still lightning storm     2.62
still squall    squall    34 --demo
still deck      storm     49 --camera deck
still boarding  storm     29.80 --camera bow --elevation 24 --orbit -47 --zoom 1.12
still rush      storm     37.26 --camera bow --elevation 20 --orbit -44 --seed 7 --ship frigate --zoom 1.17 --forces --no-flash
still chart     race      18.5 --chart --demo
still race      race      9.1 --demo --orbit -53 --elevation 15 --zoom 1.23
still shore     race      44.7 --course 334 --orbit 57 --elevation 3 --zoom 1.08
still night     night     13
still crossing  crossing  11 --elevation 5 --orbit 11 --zoom 1.15
still lee       lee       12 --hud
still fleet     fleet     32 --fleet 512 --camera survey --orbit 23 --zoom 1.95 --elevation -19
still orders    chop      14 --demo --rig-list --forces
still wind      swell     10 --weather-panel
still guide     calm      4 --guide
still pixel     swell     9 --pixel
still knockdown trials/knockdown.json 66.82 --camera survey --forces --rig-list --no-flash --orbit -43 --elevation -14 --zoom 0.87
