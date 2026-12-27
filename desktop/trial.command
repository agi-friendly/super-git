#!/bin/sh
set -eu
checkout=$(CDPATH= cd "$(dirname "$0")/.." && pwd -P)
app="$checkout/target/Super Git Organizer.app/Contents/MacOS/SuperGit"
if [ ! -x "$app" ]; then
    "$checkout/desktop/build.sh"
fi
# Keep relative workspace arguments anchored at the caller's directory.
exec "$app" "$@"
