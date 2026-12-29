#!/usr/bin/env bash
# Takes the libraries made for Clover Notebook from their own repository into
# libraries/clover, at the version below. Never change them there.
set -euo pipefail

version=901564846c309a8f504645abf425b0ad7021238ca48d395c573d7d2b65ff201d
cd "$(dirname "$0")/../libraries/clover"
from=https://raw.githubusercontent.com/clover-notebook/clover-libraries/$version
for name in plot picture sound stats microui_raylib; do
  curl -sSfL --connect-timeout 30 --speed-limit 1000 --speed-time 60 --retry 8 --retry-all-errors -o "$name.h" "$from/$name/$name.h"
done
curl -sSfL --connect-timeout 30 --speed-limit 1000 --speed-time 60 --retry 8 --retry-all-errors -o LICENSE "$from/LICENSE"
