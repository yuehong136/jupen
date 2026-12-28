#!/bin/sh
# Install Jupen on macOS (Apple silicon) or Linux (x86_64), for this user only. No root.
#
#   curl -fsSL https://raw.githubusercontent.com/yuehong136/jupen/main/install.sh | sh
#
# Run it again to update. To remove Jupen but keep your settings and keys:
#
#   curl -fsSL https://raw.githubusercontent.com/yuehong136/jupen/main/install.sh | sh -s -- --uninstall
#
# On Windows, use Jupen-Setup.exe from the release page instead.
set -eu

from=${JUPEN_FROM:-https://github.com/yuehong136/jupen/releases/latest/download}
bin=$HOME/.local/bin
app=$HOME/Applications/Jupen.app

die() { echo "jupen: $*" >&2; exit 1; }

case "$(uname -s) $(uname -m)" in
  'Darwin arm64') system=macos file=Jupen-macos-arm64.zip ;;
  'Linux x86_64') system=linux file=jupen-linux-x86_64 ;;
  *) die "no build for $(uname -s) on $(uname -m) yet" ;;
esac

# Only the copy this script installed, not one you built yourself.
stop() {
  if [ $system = macos ]; then
    pkill -f "^$app/Contents/MacOS/jupen" || true
  else
    for one in $(pgrep -x jupen || true); do
      case "$(readlink "/proc/$one/exe" || true)" in "$bin"/jupen*) kill "$one" || true ;; esac
    done
  fi
}

if [ "${1:-}" = --uninstall ]; then
  stop
  rm -f "$bin/jupen" "$bin/jupen.replaced"
  if [ $system = macos ]; then
    rm -rf "$app" "$HOME/Library/Caches/Jupen"
  else
    rm -rf "${XDG_CACHE_HOME:-$HOME/.cache}/Jupen"
    share=${XDG_DATA_HOME:-$HOME/.local/share}
    rm -f "$share/applications/app.jupen.desktop" "$share/icons/hicolor/256x256/apps/app.jupen.png" \
      "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/app.jupen.desktop"
  fi
  echo "Jupen is removed. Your settings and keys are still here."
  exit
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
echo "Downloading $file"
curl -fsSL --proto '=https,file' "$from/SHA256SUMS" -o "$tmp/SHA256SUMS"
curl -fL --progress-bar --proto '=https,file' "$from/$file" -o "$tmp/$file"
want=$(awk -v file="$file" '$2 == file { print $1 }' "$tmp/SHA256SUMS")
if command -v sha256sum >/dev/null; then got=$(sha256sum "$tmp/$file"); else got=$(shasum -a 256 "$tmp/$file"); fi
[ -n "$want" ] && [ "$want" = "${got%% *}" ] || die "the download does not match SHA256SUMS, so nothing was installed"

mkdir -p "$bin"
if [ $system = macos ]; then
  ditto -x -k "$tmp/$file" "$tmp/new"
  "$tmp/new/Jupen.app/Contents/MacOS/jupen" --version >/dev/null || die "this build does not run here, so nothing was installed"
  stop
  mkdir -p "$HOME/Applications"
  rm -rf "$app"
  mv "$tmp/new/Jupen.app" "$app"
  ln -sf "$app/Contents/MacOS/jupen" "$bin/jupen"
  open "$app"
  echo "Jupen is in $app and is open now."
  echo "It will ask you to allow it in System Settings > Privacy & Security > Accessibility."
  echo "On macOS 27.3 or newer the page is System & App Protection Override, and you can pick just the apps you write in."
else
  chmod +x "$tmp/$file"
  "$tmp/$file" --version >/dev/null || die "this build does not run here, so nothing was installed. It needs Ubuntu 24.04, Debian 13 or newer"
  stop
  # A rename, so a copy that is still running is not written over.
  mv "$tmp/$file" "$bin/jupen.new" && mv -f "$bin/jupen.new" "$bin/jupen"
  for lib in libxkbcommon-x11.so.0 libvulkan.so.1; do
    PATH=$PATH:/sbin:/usr/sbin ldconfig -p | grep -qF "$lib" ||
      echo "Jupen needs $lib, which is missing here. On Ubuntu or Debian: sudo apt install libxkbcommon-x11-0 mesa-vulkan-drivers"
  done
  if [ -n "${WAYLAND_DISPLAY:-}" ]; then
    case "${XDG_CURRENT_DESKTOP:-}" in
      *GNOME*) echo "GNOME will ask you twice the first time: to add the shortcut, and to let Jupen paste." ;;
      *) echo "On Wayland, Jupen is only tested with GNOME 48 or newer. If the shortcut does nothing, use an X11 session." ;;
    esac
  fi
  if [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
    # It adds itself to the app menu the first time it runs.
    nohup "$bin/jupen" >/dev/null 2>&1 &
    echo "Jupen is in $bin/jupen and is open now."
  else
    echo "Jupen is in $bin/jupen. Run it once from your desktop: jupen"
  fi
fi
case ":$PATH:" in *":$bin:"*) ;; *) echo "Add $bin to your PATH to use the jupen command in a terminal." ;; esac
