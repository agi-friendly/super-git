#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
fresh=false
if [ "${1:-}" = "--fresh" ]; then
    fresh=true
    shift
fi
if [ "$#" -gt 1 ] || { [ "$#" -eq 1 ] && [ "$1" != "--check" ]; }; then
    echo "Usage: desktop/https.command [--fresh] [--check]" >&2
    exit 2
fi
app="$PWD/target/Super Git Incremental.app/Contents/MacOS/SuperGit"
if [ ! -x "$app" ]; then
    desktop/build.sh
fi

demo="$PWD/target/https-demo"
# A repeatable demo must never reset or discard a previous commit or draft.
if [ "$fresh" = true ]; then
    demo=$(mktemp -d "$PWD/target/https-demo.XXXXXX")
fi
# The local HTTPS origin and its test trust end with this app instance.
exec python3 -B desktop/tests/https_demo.py "$demo" "$app" "$@"
