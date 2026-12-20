#!/usr/bin/env bash
# Builds the C example's port, and a check of its recorded cases with no IO, by Rattle's bootstrap
# path: antt alone, through Rattle's own reference/stage0/stage0.sh. Nothing is proved: that script
# takes only --unproved, and its front end is the reference, not the compiler.
#
#   experiments/antt-stage0/run.sh <RATTLE CHECKOUT>/rattle [WORK FOLDER]
#
# It needs antt, which stage 0 of Rattle's bootstrap builds at rattle/build/cargo/release/antt.

set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
rattle=$(realpath "${1:?give the rattle/ folder of a Rattle checkout}")
work=$(realpath -m "${2:-$HOME/rattle-anything-stage0}")
[ -x "$rattle/build/cargo/release/antt" ] || { echo "no antt in $rattle/build/cargo/release: build it first" >&2; exit 1; }

mkdir -p "$work/port/src" "$work/app/src"
cp "$repo/examples/c-checksum/port/src/lib.rt" "$work/port/src/lib.rt"
# stage0.sh reads only .rt files, so the port's .rs file gets the dialect's attribute and another name.
{ echo '#![dialect(Rust)]'; echo; cat "$repo/examples/c-checksum/port/src/port.rs"; } > "$work/port/src/port.rt"
python3 "$here/embed.py" "$repo/examples/c-checksum/recording/cases.jsonl" "$work/app/src/main.rt"
cat > "$work/crates" <<END
core $rattle/library/core/src/lib.rt
checksum_port $work/port/src/lib.rt
app $work/app/src/main.rt checksum_port
END

export PATH=$rattle/build/cargo/release:$PATH ANTT_CACHE_DIR=$work/antt-cache WORK=$work/steps JOBS=${JOBS:-3}
(cd "$rattle" && reference/stage0/stage0.sh --unproved "$work/crates" "$work/check")

status=0
"$work/check" || status=$?
if [ "$status" -eq 0 ]; then
  echo "Every recorded case matches, through a program that Rattle's bootstrap path built."
else
  echo "The check returned $status: that many cases differ, and 255 stands for 255 or more."
fi
exit "$status"
