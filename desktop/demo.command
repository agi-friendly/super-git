#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
fresh=false
if [ "${1:-}" = "--fresh" ]; then
    fresh=true
    shift
fi
if [ "$#" -gt 1 ] || { [ "$#" -eq 1 ] && [ "$1" != "--check" ]; }; then
    echo "Usage: desktop/demo.command [--fresh] [--check]" >&2
    exit 2
fi
app="$PWD/target/Super Git Incremental.app/Contents/MacOS/SuperGit"
if [ ! -x "$app" ]; then
    desktop/build.sh
fi

demo="$PWD/target/history-demo"
# A repeatable demo must never reset or discard a previous commit or draft.
if [ "$fresh" = true ]; then
    demo=$(mktemp -d "$PWD/target/history-demo.XXXXXX")
fi
if [ ! -f "$demo/repos/expected.json" ]; then
    python3 -B desktop/tests/fixture.py create "$demo/repos" --folders --work
fi
export HOME="$demo/repos/.home" XDG_CONFIG_HOME="$demo/repos/.home"
export SUPER_GIT_DESKTOP_HOME="$demo/state" SUPER_GIT_HOME="$demo/cli"
export GIT_CONFIG_NOSYSTEM=1 SUPER_GIT_DEMO_ROOT="$demo/repos"
exec "$app" "$@" --tabs "$demo/repos/atlas" "$demo/repos/comet" \
    "$demo/repos/beacon" "$demo/repos/Atlas Review"
