#!/bin/sh
# Adds Clover Notebook to the menu of your desktop, for you only and without an
# administrator:
#   ./install.sh           installs or updates it
#   ./install.sh --remove  removes it, and leaves your settings and projects
set -eu

from=$(cd "$(dirname "$0")" && pwd)
app=$HOME/.local/lib/clover-notebook
start=$HOME/.local/bin/clover-notebook
share=${XDG_DATA_HOME:-$HOME/.local/share}
entry=$share/applications/clover-notebook.desktop
icon=$share/icons/hicolor/scalable/apps/clover-notebook.svg

if [ "$from" = "$app" ]; then
  echo "Run the install.sh of the folder that you unpacked." >&2
  exit 1
fi
rm -rf "$app"
rm -f "$start" "$entry" "$icon"
# So that browsers learn that the app opens links, or no longer does.
tell_desktop() {
  if command -v update-desktop-database > /dev/null; then
    update-desktop-database "$share/applications" 2> /dev/null || true
  fi
}
if [ "${1:-}" = --remove ]; then
  tell_desktop
  echo "Clover Notebook is removed. Your settings are still in ~/.config/clover-notebook."
  exit
fi

mkdir -p "$app" "$(dirname "$start")" "$(dirname "$entry")" "$(dirname "$icon")"
cp "$from/clover-notebook" "$from/licenses.html" "$from/LICENSE.txt" "$app/"
ln -s "$app/clover-notebook" "$start"
cp "$from/clover-notebook.svg" "$icon"
# With the whole path, because ~/.local/bin isn't always in PATH.
sed "s|^Exec=clover-notebook|Exec=\"$app/clover-notebook\"|" "$from/clover-notebook.desktop" > "$entry"
tell_desktop
echo "Clover Notebook is in your menu now, and starts with: $start"
if ! command -v clang++ > /dev/null && ! command -v g++ > /dev/null; then
  echo "It needs a compiler. Install clang or g++ with the package manager of your system."
fi
