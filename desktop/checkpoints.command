#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
fresh=false
if [ "${1:-}" = "--fresh" ]; then
    fresh=true
    shift
fi
if [ "$#" -gt 1 ] || { [ "$#" -eq 1 ] && [ "$1" != "--check" ]; }; then
    echo "Usage: desktop/checkpoints.command [--fresh] [--check]" >&2
    exit 2
fi
app="$PWD/target/Super Git Review.app/Contents/MacOS/SuperGit"
if [ ! -x "$app" ]; then
    desktop/build.sh
fi

demo="$PWD/target/checkpoint-demo"
# A repeatable demo must never reset or discard a previous commit or draft.
if [ "$fresh" = true ]; then
    demo=$(mktemp -d "$PWD/target/checkpoint-demo.XXXXXX")
fi
if [ ! -f "$demo/repos/expected.json" ]; then
    python3 -B desktop/tests/checkpoint_demo.py "$demo" "$(dirname "$app")"
fi
export HOME="$demo/repos/.home" XDG_CONFIG_HOME="$demo/repos/.home"
export SUPER_GIT_DESKTOP_HOME="$demo/state" SUPER_GIT_HOME="$demo/cli"
export GIT_CONFIG_NOSYSTEM=1 SUPER_GIT_DEMO_ROOT="$demo/repos"
export GIT_ALLOW_PROTOCOL="" GIT_NO_LAZY_FETCH=1 GIT_TERMINAL_PROMPT=0
exec "$app" "$@" --all --tabs "$demo/repos/atlas" "$demo/repos/comet" \
    "$demo/repos/Atlas Review" "$demo/repos/empty"
