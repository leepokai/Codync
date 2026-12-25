#!/bin/sh
# Codync installer — curl -fsSL https://raw.githubusercontent.com/leepokai/Codync/main/packaging/install.sh | sh
#
#   macOS: the Codync app (the host ships inside it)
#   Linux: codync-host, plus the desktop app when a display is present
#
# Options (after `sh -s --`):
#   --host-only   only codync-host (headless Macs, servers)
#   --app         Linux: also install the desktop app without a display
# Environment:
#   CODYNC_VERSION  a release tag such as v2.2.1 (default: latest)
#   CODYNC_RELEASES_URL  another release channel with GitHub's layout (dev cloud computers: the dev channel, which
#                   has the host only: use it with --host-only)
#   CODYNC_BIN_DIR  where binaries go (default: ~/.local/bin, /usr/local/bin as root)
set -eu

HOST_ONLY=0
FORCE_APP=0
for arg in "$@"; do
  case $arg in
    --host-only) HOST_ONLY=1 ;;
    --app) FORCE_APP=1 ;;
    *) echo "Unknown option: $arg" >&2; exit 2 ;;
  esac
done

say() { printf '\033[1m==>\033[0m %s\n' "$*"; }
die() { printf '\033[31merror:\033[0m %s\n' "$*" >&2; exit 1; }

RELEASES=${CODYNC_RELEASES_URL:-https://github.com/leepokai/Codync/releases}
RELEASES=${RELEASES%/}
VERSION=${CODYNC_VERSION:-latest}
if [ "$VERSION" = latest ]; then BASE=$RELEASES/latest/download; else BASE=$RELEASES/download/v${VERSION#v}; fi

case $(uname -s) in
  Darwin) OS=macos ;;
  Linux) OS=linux ;;
  *) die "Codync supports macOS and Linux." ;;
esac
case $(uname -m) in
  arm64 | aarch64) ARCH=arm64 ;;
  x86_64 | amd64) ARCH=x86_64 ;;
  *) die "Unsupported CPU: $(uname -m) (x86_64 and arm64 only)." ;;
esac

if [ "$(id -u)" = 0 ]; then BIN_DIR=${CODYNC_BIN_DIR:-/usr/local/bin}; else BIN_DIR=${CODYNC_BIN_DIR:-$HOME/.local/bin}; fi
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT

# Downloads a release asset into $TMP and checks it against its .sha256.
fetch() {
  say "Downloading $1"
  curl -fL --progress-bar -o "$TMP/$1" "$BASE/$1" || die "download failed: $BASE/$1"
  curl -fsSL -o "$TMP/$1.sha256" "$BASE/$1.sha256" || die "checksum missing: $BASE/$1.sha256"
  want=$(cut -d' ' -f1 "$TMP/$1.sha256")
  if command -v sha256sum >/dev/null; then got=$(sha256sum "$TMP/$1" | cut -d' ' -f1); else got=$(shasum -a 256 "$TMP/$1" | cut -d' ' -f1); fi
  [ "$want" = "$got" ] || die "checksum mismatch for $1"
}

# Replaces $2 with $1 by rename, so a running binary is never overwritten in place.
place() {
  mkdir -p "$(dirname "$2")"
  cp "$1" "$2.new" && chmod 755 "$2.new" && mv -f "$2.new" "$2"
}

# Says what this system lacks for Remote screen, which is optional.
screen_note() {
  code=0
  # A helper from before --check starts for good instead of answering: nothing is known then (124).
  missing=$(timeout 10 "$1" --check 2>"$TMP/screen-check") || code=$?
  case $code in 0 | 124) return 0 ;; esac
  if grep -q 'version `GLIBC_' "$TMP/screen-check"; then
    say "Remote screen won't run here: it needs Ubuntu 22.04, Debian 12 or newer (glibc 2.34). Everything else works."
  else
    say "Optional: to see this computer's screen from your phone, install ${missing:-GStreamer 1.20 or newer}."
  fi
}

install_host() {
  name=codync-host-$OS-$ARCH
  fetch "$name.tar.gz"
  tar xzf "$TMP/$name.tar.gz" -C "$TMP"
  place "$TMP/$name/codync-host" "$BIN_DIR/codync-host"
  # Linux: the Remote screen helper, which the host starts from beside itself. It may not run here: the host does
  # without it, and asks it why to tell the apps, so it is installed either way.
  if [ -f "$TMP/$name/codync-screen" ]; then
    place "$TMP/$name/codync-screen" "$BIN_DIR/codync-screen"
    screen_note "$BIN_DIR/codync-screen"
  fi
  # Linux: the computer-use driver bots act through, also started from beside the host.
  if [ -f "$TMP/$name/cua-driver" ]; then place "$TMP/$name/cua-driver" "$BIN_DIR/cua-driver"; fi
  say "Installed $("$BIN_DIR/codync-host" --version) to $BIN_DIR"
  restart_service "$BIN_DIR/codync-host"
}

# Restarts the background host if its service runs the binary at $1.
restart_service() {
  if [ $OS = linux ]; then
    unit=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/codync-host.service
    grep -qF "$1" "$unit" 2>/dev/null && systemctl --user restart codync-host && say "Restarted the codync-host service"
  else
    grep -qF "$1" "$HOME/Library/LaunchAgents/com.pokai.codync.host.plist" 2>/dev/null &&
      launchctl kickstart -k "gui/$(id -u)/com.pokai.codync.host" && say "Restarted the codync-host service"
  fi
  return 0
}

install_mac_app() {
  fetch codync-macos.dmg
  mnt=$TMP/mnt
  hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mnt" "$TMP/codync-macos.dmg"
  osascript -e 'tell application id "com.pokai.Codync" to quit' >/dev/null 2>&1 || true
  sudo=""
  [ -w /Applications ] || sudo=sudo
  $sudo rm -rf /Applications/Codync.app
  $sudo ditto "$mnt/Codync.app" /Applications/Codync.app
  hdiutil detach -quiet "$mnt"
  mkdir -p "$BIN_DIR" && ln -sf /Applications/Codync.app/Contents/Resources/codync-host "$BIN_DIR/codync-host"
  say "Installed Codync.app to /Applications"
  restart_service /Applications/Codync.app/Contents/Resources/codync-host
  open /Applications/Codync.app
}

install_linux_app() {
  name=codync-linux-$ARCH
  fetch "$name.AppImage"
  place "$TMP/$name.AppImage" "$BIN_DIR/codync"
  data=${XDG_DATA_HOME:-$HOME/.local/share}
  [ "$(id -u)" = 0 ] && data=/usr/local/share
  # The icon the entry names, from the AppImage itself (its runtime extracts without FUSE). Without it the
  # launcher shows a generic one, so a failure here doesn't stop the install.
  if (cd "$TMP" && "$BIN_DIR/codync" --appimage-extract 'usr/share/icons/*' >/dev/null 2>&1) &&
    [ -d "$TMP/squashfs-root/usr/share/icons/hicolor" ]; then
    mkdir -p "$data/icons" && cp -R "$TMP/squashfs-root/usr/share/icons/hicolor" "$data/icons/"
  fi
  # GNOME ties a window to the entry named after its Wayland app ID, which Electron takes from the app's name
  # (package.json has no desktopName): codync. An entry under another name shows as a second app in the Dock.
  mkdir -p "$data/applications"
  rm -f "$data/applications/com.pokai.Codync.desktop"
  cat > "$data/applications/codync.desktop" <<EOF
[Desktop Entry]
Name=Codync
Comment=Your coding agents as teammates
Exec=$BIN_DIR/codync %U
Icon=codync
Terminal=false
Type=Application
Categories=Development;
MimeType=x-scheme-handler/codync;x-scheme-handler/com.pokai.codync;
StartupWMClass=Codync
EOF
  # The line under the name in other languages, which the AppImage's own entry has (apps/desktop/tools/package-texts.cjs).
  (cd "$TMP" && "$BIN_DIR/codync" --appimage-extract codync.desktop >/dev/null 2>&1 &&
    grep '^Comment\[' squashfs-root/codync.desktop) >> "$data/applications/codync.desktop" || true
  say "Installed the Codync desktop app to $BIN_DIR/codync"
  if command -v ldconfig >/dev/null && ! ldconfig -p 2>/dev/null | grep -q libfuse.so.2; then
    echo "   AppImages need FUSE 2 to start (Ubuntu: sudo apt install libfuse2t64)."
  fi
}

if [ $OS = macos ] && [ $HOST_ONLY = 0 ]; then
  install_mac_app
  echo
  echo "Codync is open and sets up the host on its own. Pair your phone from the menu bar: Pair phone…"
else
  install_host
  if [ $OS = linux ] && [ $HOST_ONLY = 0 ] && { [ $FORCE_APP = 1 ] || [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; }; then
    install_linux_app
  fi
  echo
  echo "Next:"
  echo "  codync-host install   # run in the background (again after upgrading from another path)"
  echo "  codync-host pair      # QR code for the iPhone"
fi

case :$PATH: in
  *:"$BIN_DIR":*) ;;
  *) echo; echo "Add $BIN_DIR to your PATH: export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac
