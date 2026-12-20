#!/usr/bin/env bash
# The first real Rattle build of a ported unit: runs the gate on the example, which proves the port and
# its replay program and replays every recorded case through the program that Rattle made, and keeps a log.
# Nothing in it has run against a Rattle toolchain yet, so a failure here is news, not a mistake of yours.
#
#   scripts/first-rattle-build.sh [RATTLE CHECKOUT] [WORK FOLDER]
#
# Defaults: ~/rattle, and ~/rattle-anything-first-build for a copy of examples/c-checksum.

set -uo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
checkout=${1:-$HOME/rattle}
work=${2:-$HOME/rattle-anything-first-build}
compiler="$checkout/rattle/build/rattle"

stop() { echo "stop: $*" >&2; exit 1; }

[ -x "$compiler" ] || stop "no compiler at $compiler. Run scripts/build-rattle.sh first."
command -v bazel >/dev/null || stop "bazel is not installed. Install Bazelisk as \`bazel\`."
command -v cargo >/dev/null || stop "cargo is not installed."

if [ ! -d "$work" ]; then
  cp -r "$here/examples/c-checksum" "$work" || stop "could not copy the example to $work"
fi
log="$work/first-build.log"
: > "$log"

step() { echo; echo "== $*"; }
status=0
{
  step "this machine"
  uname -srm
  grep -m1 'model name' /proc/cpuinfo
  awk '/^MemTotal:/ { printf "memory: %d GiB\n", $2 / 1048576 }' /proc/meminfo
  bazel --version
  sha256sum "$compiler"

  step "build this tool"
  (cd "$here" && cargo build --release) || exit 10
  tool="$here/target/release/rattle-anything"

  step "point the unit at Rattle"
  "$tool" toolchain "$work" --rattle "$checkout/rattle" || exit 11

  step "rehearsal with rustc, for comparison"
  "$tool" replay "$work" --stand-in || echo "(the rehearsal failed, carrying on)"

  step "the gate: the checks, the Rattle build with proofs on, and the replay through its program"
  "$tool" gate "$work"
  gate=$?
  [ "$gate" -eq 0 ] || exit $((20 + gate))

  step "done"
  echo "Every step passed."
} 2>&1 | tee -a "$log"
status=${PIPESTATUS[0]}

echo
case "$status" in
  0) echo "It all passed. Send back $log all the same: the first real build is worth reading." ;;
  21) echo "The gate failed: a check, the Rattle build or the replay. The Rattle build is the step nobody has run before. Send back $log" ;;
  22) echo "The gate could not run. Send back $log" ;;
  *) echo "It stopped at a step (code $status). Send back $log" ;;
esac
exit "$status"
