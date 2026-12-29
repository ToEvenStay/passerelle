#!/bin/sh
# Installs Timonerie, a small macOS app that completes the menu bar and the Dock.
#   curl -fsSL https://timonerie.toevenstay.com/install.sh | sh
#
# What it does: downloads the latest release from GitHub, checks its SHA-256,
# copies Timonerie.app to /Applications (or ~/Applications) and opens it. No sudo.
# To uninstall, quit Timonerie and move the app to the Trash.
set -eu

fail() {
    echo "Timonerie: $1" >&2
    exit 1
}

main() {
    base="${TIMONERIE_URL:-https://github.com/ToEvenStay/timonerie/releases/latest/download}"

    [ "$(uname -s)" = Darwin ] || fail "this installer is for macOS."
    [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ] ||
        fail "an Apple Silicon Mac (M1 or later) is required."
    version=$(sw_vers -productVersion)
    major=${version%%.*}
    rest=${version#*.}
    minor=${rest%%.*}
    if [ "$major" -lt 14 ] || { [ "$major" -eq 14 ] && [ "$minor" -lt 4 ]; }; then
        fail "macOS 14.4 or later is required (this Mac runs $version)."
    fi

    tmp=$(mktemp -d)
    trap 'hdiutil detach -quiet "$tmp/image" 2>/dev/null || true; rm -rf "$tmp"' EXIT

    echo "Downloading Timonerie..."
    curl -fsSL "$base/Timonerie.dmg" -o "$tmp/Timonerie.dmg" || fail "download failed."
    curl -fsSL "$base/Timonerie.dmg.sha256" -o "$tmp/Timonerie.dmg.sha256" || fail "download failed."
    (cd "$tmp" && shasum -a 256 -c Timonerie.dmg.sha256 >/dev/null 2>&1) ||
        fail "the downloaded file is damaged (checksum mismatch). Please try again."

    mkdir "$tmp/image"
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$tmp/image" "$tmp/Timonerie.dmg" ||
        fail "could not open the disk image."

    dir="${TIMONERIE_DIR:-/Applications}"
    if [ ! -w "$dir" ]; then
        dir="$HOME/Applications"
        mkdir -p "$dir"
    fi

    # Copy next to the old version first, so a failed copy never leaves you without the app.
    rm -rf "$dir/.Timonerie.new"
    ditto "$tmp/image/Timonerie.app" "$dir/.Timonerie.new" || fail "could not copy to $dir."
    pkill -f "^$dir/Timonerie.app/Contents/MacOS/timonerie" 2>/dev/null || true
    # Timonerie used to be called Passerelle: same app, same settings, so it takes its place.
    pkill -f "^$dir/Passerelle.app/Contents/MacOS/passerelle" 2>/dev/null || true
    # Without a paid certificate, macOS ties permissions to one exact version and would
    # keep dead entries for the old one. Clear them, for this app only, so the new one can ask.
    if [ -d "$dir/Timonerie.app" ] || [ -d "$dir/Passerelle.app" ]; then
        tccutil reset All com.toevenstay.passerelle >/dev/null 2>&1 || true
    fi
    rm -rf "$dir/Timonerie.app" "$dir/Passerelle.app"
    mv "$dir/.Timonerie.new" "$dir/Timonerie.app"

    echo "Installed in $dir/Timonerie.app"
    [ -n "${TIMONERIE_NO_OPEN:-}" ] || open "$dir/Timonerie.app"
}

# Everything runs from here, so a download cut halfway executes nothing.
main
