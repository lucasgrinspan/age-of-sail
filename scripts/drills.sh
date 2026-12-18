#!/usr/bin/env bash
# Export instrumented trials and extended waterline views. Arguments optionally select one or more drills.
set -euo pipefail
cd "$(dirname "$0")/.."
out="${OUT:-captures}"
cargo build --release
app="${CARGO_TARGET_DIR:-target}/release/age-of-sail"
mkdir -p "$out"
drill() {
    local name=$1 sea=$2 start=$3 duration=$4 fps=$5 size=$6
    shift 6
    local -a launch=(-s "$sea")
    if [[ "$sea" == *.json ]]; then launch=(--replay "$sea"); fi
    "$app" "${launch[@]}" --time "$start" --duration "$duration" --fps "$fps" \
        --size "$size" --no-flash "$@" --clip "$out/$name.mp4"
}
if (($#==0)); then
    set -- tack brace aback squall crossing-loads lee race shore boarding frigate knockdown cape gale
fi
for take in "$@"; do
    case "$take" in
        tack) drill "$take" chop 11.5 24 60 1920x1080 --demo --rig-list ;;
        brace) drill "$take" chop 4 24 30 1600x900 --orders trials/brace.orders --rig-list ;;
        aback) drill "$take" chop 16 30 30 1600x900 --orders trials/back.orders --forces --rig-list ;;
        squall) drill "$take" squall 13.5 36 30 1600x900 --demo --hud ;;
        crossing-loads) drill "$take" crossing 8.5 13 60 1600x900 --demo --forces ;;
        lee) drill "$take" lee 4 25 60 1600x900 --demo --hud ;;
        race) drill "$take" race 0 96 30 1600x900 --demo --chart ;;
        shore) drill "$take" race 36 20 60 1920x1080 --course 334 --orbit 14 --pan 1 --elevation 3 --zoom 1.08 ;;
        boarding) drill "$take" storm 27 9 60 1920x1080 --camera bow --elevation 24 --orbit -47 --zoom 1.12 ;;
        frigate) drill "$take" storm 34.5 10 60 1920x1080 --camera bow --elevation 20 --orbit -44 --zoom 1.17 --ship frigate --seed 7 --forces ;;
        knockdown) drill "$take" trials/knockdown.json 54 22 60 1920x1080 --camera survey --forces --rig-list --zoom 0.87 --orbit -43 --elevation -14 ;;
        cape) drill "$take" swell 17.8 22 60 1920x1080 --camera beam --orbit -159 --pan 1.2 --zoom 0.84 --elevation -3 ;;
        gale) drill "$take" storm 20 30 60 1920x1080 --camera beam --orbit -203 --pan 2.3 --zoom 0.89 ;;
        *) echo "Unknown drill $take" >&2; exit 2 ;;
    esac
done
