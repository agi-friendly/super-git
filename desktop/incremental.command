#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
if [ "${1:-}" = "--fresh" ]; then
    shift
fi
if [ "$#" -gt 1 ] || { [ "$#" -eq 1 ] && [ "$1" != "--check" ]; }; then
    echo "Usage: desktop/incremental.command [--fresh] [--check]" >&2
    exit 2
fi
app="$PWD/target/Super Git Incremental.app/Contents/MacOS/SuperGit"
if [ ! -x "$app" ]; then
    desktop/build.sh
fi

# Each run has a new disposable origin, client and private session. The
# server advances once after the first approved Atlas transfer.
mkdir -p target
demo=$(mktemp -d "$PWD/target/incremental-demo.XXXXXX")
# The local HTTPS origin and its test trust end with this app instance.
exec python3 -B desktop/tests/https_demo.py "$demo" "$app" --incremental "$@"
