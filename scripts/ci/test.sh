#!/usr/bin/env bash
# Keep the installed toolchain and cache when switching to a clean test home.
set -euo pipefail
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"

# The application discards inherited GIT_CONFIG_GLOBAL and GIT_CONFIG_SYSTEM
# paths. Isolate the default config locations for every descendant as well.
for name in "${!GIT_@}" "${!SUPER_GIT_@}"; do
    unset "$name"
done
root=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/super-git-tests.XXXXXXXX")
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" XDG_CONFIG_HOME="$root/xdg" TMPDIR="$root/tmp"
mkdir "$HOME" "$XDG_CONFIG_HOME" "$TMPDIR"
export GIT_CONFIG_NOSYSTEM=1 GIT_ATTR_NOSYSTEM=1

cargo test
