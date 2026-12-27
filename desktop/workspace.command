#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
exec python3 -B desktop/tests/workspace_launcher.py "$@"
