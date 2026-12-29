#!/usr/bin/env bash
# Makes a Mac of GitHub like one where nobody installed Xcode or its Command Line Tools.
# Never run it on a computer of your own.
set -euo pipefail

if [ "${GITHUB_ACTIONS:-}" != true ]; then
  echo "This is only for the machines of GitHub" >&2
  exit 1
fi
for place in /Applications/Xcode*.app /Library/Developer/CommandLineTools; do
  if [ -e "$place" ]; then sudo mv "$place" "$place.hidden"; fi
done
sudo xcode-select --reset
if xcode-select -p 2> /dev/null; then
  echo "Apple's tools are still there" >&2
  exit 1
fi
echo "Apple's tools are hidden"
