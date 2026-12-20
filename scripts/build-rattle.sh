#!/usr/bin/env bash
# Builds the Rattle toolchain from source: checks this machine first, then runs Rattle's own
# bootstrap and keeps a log. Rattle's README gives four to six hours on 12 cores with 32 GiB.
#
#   scripts/build-rattle.sh [FOLDER]        FOLDER is where the checkout goes, ~/rattle by default
#
# It runs in the foreground, so leave the terminal open, and keep the computer from sleeping.
# In WSL a background job dies when the last terminal closes, which is why this doesn't detach.

set -euo pipefail

dest=${1:-$HOME/rattle}
problems=0

stop() { echo "stop: $*" >&2; exit 1; }
bad() { echo "  no: $*" >&2; problems=$((problems + 1)); }
ok() { echo "  ok: $*"; }
warn() { echo "  note: $*"; }

echo "Checking this machine"

[ "$(uname -s)" = Linux ] && [ "$(uname -m)" = x86_64 ] || stop "Rattle builds only on x86-64 Linux, and this is $(uname -s) $(uname -m)"
if grep -qw avx2 /proc/cpuinfo; then ok "the processor has AVX2"; else bad "the processor has no AVX2"; fi

in_wsl=false
if grep -qi microsoft /proc/version 2>/dev/null; then in_wsl=true; fi

memory_kb=$(awk '/^MemTotal:/ { print $2 }' /proc/meminfo)
memory_gib=$((memory_kb / 1048576))
# A machine sold as 32 GB reports a little under 32 GiB, so the line is 30.
if [ "$memory_kb" -ge $((30 * 1048576)) ]; then
  ok "$memory_gib GiB of memory, $(nproc) cores"
else
  bad "$memory_gib GiB of memory, and the bootstrap asks for 32 GiB"
  if $in_wsl; then
    echo "      WSL gives Linux half of Windows' memory unless told otherwise. In Windows, put" >&2
    echo "          [wsl2]" >&2
    echo "          memory=48GB" >&2
    echo "      in %UserProfile%\\.wslconfig, run  wsl --shutdown  and open WSL again." >&2
  fi
fi

for tool in git gcc cargo rustup realpath sha256sum; do
  if command -v "$tool" >/dev/null; then ok "$tool"; else bad "$tool is not installed"; fi
done
if [ "${BASH_VERSINFO[0]}" -gt 4 ] || { [ "${BASH_VERSINFO[0]}" -eq 4 ] && [ "${BASH_VERSINFO[1]}" -ge 4 ]; }; then
  ok "bash $BASH_VERSION"
else
  bad "bash $BASH_VERSION, and the bootstrap needs 4.4 or later"
fi
coreutils=$(sort --version 2>/dev/null | head -n 1 | grep -oE '[0-9]+\.[0-9]+' | head -n 1 || true)
if [ -n "$coreutils" ] && [ "$(printf '%s\n8.31\n' "$coreutils" | sort -V | head -n 1)" = 8.31 ]; then
  ok "coreutils $coreutils"
else
  bad "coreutils ${coreutils:-unknown}, and the bootstrap needs GNU coreutils 8.31 or later"
fi
# The bootstrap itself doesn't call Bazel, but every proved build afterwards does.
if command -v bazel >/dev/null; then
  ok "bazel"
else
  warn "bazel is not installed. Install Bazelisk as \`bazel\` before the first proved build."
fi

parent=$(dirname "$(realpath -m "$dest")")
case "$(realpath -m "$dest")" in
  /mnt/[a-z]/*) bad "$dest is on a Windows drive. Put the checkout in Linux's own files, such as ~/rattle: it has tens of thousands of files and many links." ;;
  *) ok "the checkout goes to $dest" ;;
esac
mkdir -p "$parent"
free_gb=$(df -BG --output=avail "$parent" | tail -n 1 | tr -dc '0-9')
# Rattle's README asks for about 10 GB to use it and gives no figure for the bootstrap. 40 is this script's own margin.
if [ "$free_gb" -ge 40 ]; then ok "$free_gb GB free there"; else warn "only $free_gb GB free there. The bootstrap's own need isn't documented, so watch the disk."; fi

[ "$problems" -eq 0 ] || stop "$problems thing(s) to fix above. Nothing was built."

if [ -d "$dest/.git" ]; then
  echo "Using the checkout at $dest"
else
  echo "Cloning Rattle to $dest"
  git clone https://github.com/anthropics/rattle "$dest"
fi

(cd "$dest/antt" && rustup target add x86_64-unknown-linux-musl)

log="$dest/rattle/bootstrap.log"
echo "Bootstrapping. The log is $log. A healthy run can print nothing for an hour."
cd "$dest/rattle"
started=$(date +%s)
if ./bootstrap.sh 2>&1 | tee "$log"; then
  echo "Built $dest/rattle/build/rattle in $(( ($(date +%s) - started) / 60 )) minutes."
  echo "Next: scripts/first-rattle-build.sh $dest"
else
  stop "the bootstrap failed. Its last lines are above, and the whole log is $log"
fi
