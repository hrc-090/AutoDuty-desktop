#!/usr/bin/env bash
# Offline Linux desktop suite. Each process has its own X server and session bus.
set -euo pipefail
binary=$(realpath "${1:-target/release/autoduty}")
shift || true
cd "$(dirname "$0")/.."
if [[ ! -x "$binary" ]]; then
    echo "Build the Linux binary with cargo build --locked --release first." >&2
    exit 1
fi
sizes=(850x580 1020x700 1280x800)
if (( $# )); then sizes=("$@"); fi
for size in "${sizes[@]}"; do
    [[ $size =~ ^[0-9]+x[0-9]+$ ]] || { echo "Expected WIDTHxHEIGHT" >&2; exit 2; }
    for test in autosave settings calendar_edit month_view month_export import_review desktop large_sheet; do
        printf '%s  %s\n' "$size" "$test"
        timeout 150 xvfb-run -a -s "-screen 0 1600x1000x24" dbus-run-session -- \
            python3 "tests/$test.py" "$binary" --size "${size%x*}" "${size#*x}"
    done
done
