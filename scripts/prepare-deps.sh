#!/usr/bin/env bash
# Fetch the exact framework sources used by the desktop build.
set -euo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
mkdir -p "$root/.deps"
stage="$(mktemp -d "$root/.deps/.prepare-XXXXXXXX")"
trap 'rm -rf "$stage"' EXIT

prepare() {
  local name="$1" revision="$2" patch="${3:-}" path="$root/.deps/$1"
  if [[ -e "$path" ]]; then
    if [[ "$(git -C "$path" rev-parse HEAD)" != "$revision" ]]; then
      echo "Unexpected revision in $path" >&2
      return 1
    fi
    git -C "$path" diff --no-ext-diff --full-index --binary HEAD -- > "$stage/current.patch"
    cmp "${patch:-/dev/null}" "$stage/current.patch"
    return
  fi

  git init -q "$stage/$name"
  git -C "$stage/$name" config core.autocrlf false
  git -C "$stage/$name" fetch -q --depth 1 "https://github.com/DEEIX-AI/$name.git" "$revision"
  git -C "$stage/$name" checkout -q --detach "$revision"
  if [[ -n "$patch" ]]; then
    git -C "$stage/$name" apply "$patch"
  fi
  mv "$stage/$name" "$path"
}

prepare Winc 5fd20a1d259be4a5ec79c241a7625160ae41bd11
prepare cpui bcdaa13aae5301eb2964042f968a9532187f87b8 "$root/patches/cpui-mempad.patch"
