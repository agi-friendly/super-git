#!/bin/sh
set -eu
exec /usr/bin/python3 -I -B "$(/usr/bin/dirname "$0")/changes-practice/launcher.py" "$@"
