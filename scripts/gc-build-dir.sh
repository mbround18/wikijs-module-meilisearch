#!/usr/bin/env bash
# Prune cargo 1.100+ build output, target/<profile>/build/<crate>/<16 hex>/, which
# cargo-sweep 0.8 does not understand. Cargo writes a new variant per feature set, so a
# busy workspace grows faster than any age limit catches. Two rules:
#   - per build unit (crate + fingerprint name, e.g. foo + lib-foo), keep the newest
#     GC_BUILD_KEEP variants (default 3, 0 = off), by their newest file;
#   - of the rest, a variant goes when no file in it was modified within GC_DAYS
#     (default 14); file times only, as cargo bumps the dir's own mtime.
# Variants with no fingerprint are left to the age rule. Crate dirs this emptied go too. Old-layout build/<crate>-<hash>/ dirs are left to
# cargo-sweep. Each profile is pruned under cargo's own build locks, so a running build
# is skipped, never disturbed. Hygiene: always exits 0. Spec: specs/020-gc-build-dir.
#   scripts/gc-build-dir.sh [--dry-run]
set -u
export LC_ALL=C
days=${GC_DAYS:-14}
keep=${GC_BUILD_KEEP:-3}
dry=${1:-}
target=${CARGO_TARGET_DIR:-target}

prune() { # $1 = profile build dir; runs while holding the profile locks
  local build=$1 freed=0 d crate kb recent
  declare -A emptied=() gone=()
  # Per unit, all variants but the newest $keep. Lines are "<crate>/<unit> <newest mtime>
  # <crate>/<hash>", sorted newest first within each unit.
  (( keep > 0 )) && while IFS= read -r d; do
    d=$build/$d
    kb=$(du -sk "$d" | cut -f1); freed=$((freed + kb))
    emptied[${d%/*}]=1; gone[$d]=1
    [[ $dry == --dry-run ]] || rm -rf -- "$d"
  done < <(find "$build" -mindepth 3 -type f -printf '%T@ %P\n' 2>/dev/null | awk '
    { n = split(substr($0, index($0, " ") + 1), p, "/")
      if (length(p[2]) != 16 || p[2] !~ /^[0-9a-f]+$/) next
      v = p[1] "/" p[2]
      if (!(v in t) || $1 > t[v]) t[v] = $1
      if (n == 4 && p[3] == "fingerprint" && p[4] ~ /\.json$/ && (!(v in u) || p[4] < u[v])) u[v] = p[4] }
    END { for (v in u) { split(v, p, "/"); print p[1] "/" u[v], t[v], v } }' |
    sort -k1,1 -k2,2nr | awk -v keep="$keep" '++n[$1] > keep { print $3 }')
  for d in "$build"/*/*/; do
    d=${d%/}
    [[ -z ${gone[$d]:-} ]] || continue
    # Only the new layout: build/<crate>/<16 lower-case hex digits>.
    [[ ${d##*/} =~ ^[0-9a-f]{16}$ ]] || continue
    # Any file touched within the window keeps the variant; so does an unreadable tree.
    recent=$(find "$d" -type f -mtime "-$days" -print -quit 2>/dev/null) || continue
    [[ -z $recent ]] || continue
    kb=$(du -sk "$d" | cut -f1); freed=$((freed + kb))
    crate=${d%/*}; emptied[$crate]=1
    [[ $dry == --dry-run ]] || rm -rf -- "$d"
  done
  (( ${#emptied[@]} )) || return 0
  if [[ $dry == --dry-run ]]; then
    echo "gc: would free $(( (freed + 1023) / 1024 )) MiB in $build"
  else
    for crate in "${!emptied[@]}"; do rmdir -- "$crate" 2>/dev/null; done
    echo "gc: freed $(( (freed + 1023) / 1024 )) MiB in $build"
  fi
  return 0
}
export -f prune; export days keep dry

[[ $days =~ ^[0-9]+$ ]] || { echo "gc: GC_DAYS=$days is not a whole number of days; build dirs not pruned"; exit 0; }
[[ $keep =~ ^[0-9]+$ ]] || { echo "gc: GC_BUILD_KEEP=$keep is not a whole number; build dirs not pruned"; exit 0; }
[[ -d $target ]] || exit 0
command -v flock >/dev/null || { echo "gc: flock not found; build dirs not pruned"; exit 0; }
for build in "$target"/*/build "$target"/*/*/build; do
  [[ -d $build ]] || continue
  # Cargo splits its lock in three; hold every one that exists.
  cmd=(bash -c 'prune "$1"' _ "$build")
  for lock in "${build%/build}"/.cargo-{lock,build-lock,artifact-lock}; do
    [[ -e $lock ]] && cmd=(flock -n "$lock" "${cmd[@]}")
  done
  [[ ${cmd[0]} == flock ]] || continue   # no cargo lock: not a cargo build dir
  "${cmd[@]}" || echo "gc: ${build%/build} is building; build dirs not pruned"
done
exit 0
