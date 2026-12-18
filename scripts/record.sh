#!/usr/bin/env bash
# Render the sea trials from the running engine with actual synthesized sound.
# Optional overrides for drafting: OUT=/tmp/draft SIZE=1280x720 FPS=30 scripts/record.sh
set -euo pipefail
cd "$(dirname "$0")/.."
out="${OUT:-captures}"
size="${SIZE:-1920x1080}"
fps="${FPS:-60}"
cargo build --release
app="${CARGO_TARGET_DIR:-target}/release/age-of-sail"
mkdir -p "$out/clips"
# Only the four storm takes need another pass. Keep everything else
# identical, including the timing of the cuts.
standard="$out/clips/reel.ffconcat"
steady="$out/clips/steady.ffconcat"
echo "ffconcat version 1.0" > "$standard"
echo "ffconcat version 1.0" > "$steady"
inputs=()
quiet=()
mix=""
tracks=""
i=0
shot() {
    local name=$1 sea=$2 time=$3 duration=$4
    shift 4
    local path="$out/clips/$name.mp4"
    "$app" -s "$sea" --size "$size" --fps "$fps" --time "$time" \
        --duration "$duration" "$@" --clip "$path"
    # All clips are integer seconds with the same profile and timebase.
    # Give the video cuts exact lengths independent of AAC padding.
    printf "file '%s.mp4'\nduration %s\n" "$name" "$duration" >> "$standard"
    inputs+=(-i "$path")
    if [[ "$sea" == storm ]]; then
        name="$name-no-flash"
        path="$out/clips/$name.mp4"
        "$app" -s "$sea" --size "$size" --fps "$fps" --time "$time" \
            --duration "$duration" --no-flash "$@" --clip "$path"
    fi
    printf "file '%s.mp4'\nduration %s\n" "$name" "$duration" >> "$steady"
    quiet+=(-i "$path")
    i=$((i+1))
    local tail="$((duration-1)).89"
    mix+="[$i:a]atrim=duration=$duration,asetpts=PTS-STARTPTS,"
    mix+="afade=t=in:d=0.09,afade=t=out:st=$tail:d=0.11[a$i];"
    tracks+="[a$i]"
}

shot calm      calm      6     6  --pan 2.9 --orbit -27 --zoom 0.95
shot shore     race      42.2  4  --course 334 --orbit 13 --pan 1 --elevation 3 --zoom 1.08
shot chop      chop      9     5  --pan -4 --orbit 46 --elevation -2
shot crossing  crossing  9     7  --elevation 5 --orbit 11 --zoom 1.15
shot fleet     fleet     29    5  --fleet 512 --camera survey --orbit 1 --pan 0.6 --zoom 2.1 --elevation -14
shot swell     swell     11    5  --demo --pan 1.8 --orbit -24
shot meridian  swell     38.2  5  --demo --camera beam --orbit -166
shot deck      storm     46.8  3  --camera deck
shot boarding  storm     28.2  4  --camera bow --elevation 24 --orbit -47 --zoom 1.12
shot storm     storm     0.65  5  --orbit -1
shot drake     storm     20    5  --camera beam --orbit -157 --zoom 0.86
shot night     night     9     6  --demo --orbit 7 --elevation 4

assemble() {
    local list=$1 movie=$2
    shift 2
    ffmpeg -v error -y -copyts -f concat -i "$list" "$@" \
        -filter_complex "$mix${tracks}concat=n=$i:v=0:a=1,volume=9dB[out]" \
        -map 0:v:0 -c:v copy -map '[out]' -c:a aac -b:a 224k \
        -movflags +faststart "$movie"
    printf 'Wrote %s\n' "$movie"
}
assemble "$steady" "$out/sea-trials-no-flash.mp4" "${quiet[@]}"
assemble "$standard" "$out/sea-trials.mp4" "${inputs[@]}"
