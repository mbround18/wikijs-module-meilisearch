#!/usr/bin/env bash
# TODO(shared): 2026-12-13-gc-build-dir-pass — replace with the mbr-gen
# template's script once it ships one.
#
# Cargo 1.100+ lays build output out as target/<profile>/build/<crate>/<hash>/,
# which cargo-sweep 0.8 does not understand, so stale hashes pile up. Remove
# each <hash> dir whose newest file is older than GC_DAYS (default 14).
# Each profile is pruned under cargo's own build locks, so a running build is
# skipped, never disturbed. Hygiene: always exits 0.
#   scripts/gc-build-dir.sh [--dry-run]
set -u
days=${GC_DAYS:-14}
dry=${1:-}
target=${CARGO_TARGET_DIR:-target}

prune() { # $1 = profile build dir; runs while holding the profile lock
  local build=$1 freed=0 d kb
  for d in "$build"/*/*/; do
    d=${d%/}
    # Only the new layout: build/<crate>/<16 hex digits>.
    [[ ${d##*/} =~ ^[0-9a-f]{16}$ ]] || continue
    # Anything touched within the window keeps the whole hash dir.
    [[ -z $(find "$d" -type f -mtime "-$days" -print -quit 2>/dev/null) ]] || continue
    kb=$(du -sk "$d" | cut -f1); freed=$((freed + kb))
    [[ $dry == --dry-run ]] || rm -rf -- "$d"
  done
  [[ $dry == --dry-run ]] || find "$build" -mindepth 1 -maxdepth 1 -type d -empty -delete 2>/dev/null
  (( freed >= 1024 )) && echo "gc: $([[ $dry == --dry-run ]] && echo would free || echo freed) $((freed / 1024)) MiB in $build"
  return 0
}
export -f prune; export days dry

[[ -d $target ]] || exit 0
command -v flock >/dev/null || { echo "gc: flock not found; build dirs not pruned"; exit 0; }
for build in "$target"/*/build "$target"/*/*/build; do
  [[ -d $build ]] || continue
  cmd=(bash -c 'prune "$1"' _ "$build")
  for lock in "${build%/build}"/.cargo-{lock,build-lock,artifact-lock}; do
    [[ -e $lock ]] && cmd=(flock -n "$lock" "${cmd[@]}")
  done
  [[ ${cmd[0]} == flock ]] || continue   # no cargo lock: not a cargo build dir
  "${cmd[@]}" || echo "gc: ${build%/build} is building; build dirs not pruned"
done
exit 0
