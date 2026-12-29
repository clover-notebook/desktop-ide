#!/bin/sh
# Adds Clover Notebook to the menu of your desktop, for you only. If your system lacks a
# compiler or the debugger, its own package manager installs them, which may ask for your
# password:
#   ./install.sh           installs or updates it
#   ./install.sh --remove  removes it, and leaves your settings and projects
set -eu

from=$(cd "$(dirname "$0")" && pwd)
app=$HOME/.local/lib/clover-notebook
start=$HOME/.local/bin/clover-notebook
# Builds and runs programs from a terminal.
in_terminal=$HOME/.local/bin/clover
share=${XDG_DATA_HOME:-$HOME/.local/share}
entry=$share/applications/clover-notebook.desktop
icon=$share/icons/hicolor/scalable/apps/clover-notebook.svg

if [ "$from" = "$app" ]; then
  echo "Run the install.sh of the folder that you unpacked." >&2
  exit 1
fi
rm -rf "$app"
rm -f "$start" "$entry" "$icon"
# Another program could have this name.
is_ours() { [ "$(readlink "$in_terminal" 2> /dev/null)" = "$app/clover" ]; }
if is_ours; then rm -f "$in_terminal"; fi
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
cp "$from/clover-notebook" "$from/clover" "$from/licenses.html" "$from/LICENSE.txt" "$app/"
ln -s "$app/clover-notebook" "$start"
if [ ! -e "$in_terminal" ]; then ln -s "$app/clover" "$in_terminal"; fi
cp "$from/clover-notebook.svg" "$icon"
# With the whole path, because ~/.local/bin isn't always in PATH.
sed "s|^Exec=clover-notebook|Exec=\"$app/clover-notebook\"|" "$from/clover-notebook.desktop" > "$entry"
tell_desktop
echo "Clover Notebook is in your menu now, and starts with: $start"

# What building and debugging needs, by the names of each system.
missing=
for tool in clang++ clangd git; do
  command -v "$tool" > /dev/null || missing="$missing $tool"
done
if ! command -v lldb > /dev/null; then missing="$missing lldb"; fi
[ -n "$missing" ] || exit 0
if command -v apt-get > /dev/null; then
  set -- apt-get install -y clang clangd lldb git libx11-dev libxext-dev libxrandr-dev libxinerama-dev libxcursor-dev libxi-dev libxfixes-dev libgl-dev libasound2-dev
elif command -v dnf > /dev/null; then
  set -- dnf install -y clang clang-tools-extra lldb git libX11-devel libXext-devel libXrandr-devel libXinerama-devel libXcursor-devel libXi-devel libXfixes-devel mesa-libGL-devel alsa-lib-devel
elif command -v pacman > /dev/null; then
  set -- pacman -S --needed --noconfirm clang lldb git libx11 libxext libxrandr libxinerama libxcursor libxi libxfixes mesa alsa-lib
elif command -v zypper > /dev/null; then
  set -- zypper --non-interactive install clang clang-tools lldb git libX11-devel libXext-devel libXrandr-devel libXinerama-devel libXcursor-devel libXi-devel libXfixes-devel Mesa-libGL-devel alsa-devel
else
  echo "It needs$missing. Install them with the package manager of your system."
  exit 0
fi
echo "Your system now installs what is missing:$missing"
if [ "$(id -u)" != 0 ]; then
  if command -v sudo > /dev/null; then set -- sudo "$@"; else set -- su -c "$*"; fi
fi
if ! "$@"; then
  echo "That didn't work. Type this in a terminal, then everything is ready:"
  echo "  $*"
fi
