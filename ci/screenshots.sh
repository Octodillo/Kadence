#!/bin/sh
# Take the app's screenshots in Breeze light and dark, at 100% and 200%.
#
#   ci/screenshots.sh KADENCE OUT_DIR
#
# Each run is the self test with pictures (--screenshot-dir), about half a
# minute spent waiting for the app to settle, not computing. The first run
# goes alone, because it scans for plugins and writes the list the others
# read; the other three then run side by side. Each run's output is kept in
# OUT_DIR and shown only if the run fails.
set -eu

kadence=$1
out=$2
mkdir -p "$out"

shoot() {
    XDG_CONFIG_HOME=$(mktemp -d) QT_QPA_PLATFORM=offscreen QT_SCALE_FACTOR=$2 \
        timeout 120 "$kadence" --color-scheme "$1" \
        --screenshot-dir "$out/$1-$(($2 * 100))" > "$out/$1-$(($2 * 100)).log" 2>&1
}

# Waits for the runs named in $@ ("pid:name") and reports the ones that failed.
failed=0
finish() {
    for run in "$@"; do
        status=0
        wait "${run%%:*}" || status=$?
        if [ "$status" -ne 0 ]; then
            failed=1
            echo "screenshots: ${run#*:} failed with status $status (124 is the time limit):"
            cat "$out/${run#*:}.log"
        fi
    done
}

shoot BreezeLight 1 &
finish "$!:BreezeLight-100"

runs=
for run in "BreezeLight 2" "BreezeDark 1" "BreezeDark 2"; do
    set -- $run
    shoot "$1" "$2" &
    runs="$runs $!:$1-$(($2 * 100))"
done
finish $runs
exit $failed
