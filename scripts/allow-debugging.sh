#!/usr/bin/env bash
# macOS asks for a password before a debugger that isn't Apple's looks into a program.
# Nobody can type one on the machines of GitHub, so this answers for them.
# Never run it on a computer of your own.
set -euo pipefail

if [ "${GITHUB_ACTIONS:-}" != true ]; then
  echo "This is only for the machines of GitHub" >&2
  exit 1
fi
sudo security authorizationdb write system.privilege.taskport allow
