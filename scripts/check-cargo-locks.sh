#!/usr/bin/env bash
# Verify each checked-in Cargo workspace with its versioned lockfile.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

declare -A workspaces=()
while IFS= read -r -d '' manifest; do
    case "$manifest" in
        src/domains/domain/template/*) continue ;;
    esac
    root=$(cargo locate-project --workspace --manifest-path "$manifest" --message-format plain)
    workspaces["$root"]=1
done < <(git ls-files -z '*Cargo.toml')

for manifest in "${!workspaces[@]}"; do
    lock="${manifest%/*}/Cargo.lock"
    lock=${lock#"$PWD"/}
    if git check-ignore --no-index -v -- "$lock"; then
        printf 'Lockfile is ignored: %s\n' "$lock" >&2
        exit 1
    fi
    git ls-files --error-unmatch -- "$lock" >/dev/null
    cargo metadata --locked --format-version 1 --manifest-path "$manifest" "$@" >/dev/null
done
printf 'Verified %s Cargo workspaces.\n' "${#workspaces[@]}"
