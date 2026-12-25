#!/bin/sh
# Installs Passerelle, a small macOS app that tidies the menu bar and adds what it lacks.
#   curl -fsSL https://passerelle.toevenstay.com/install.sh | sh
#
# What it does: downloads the latest release from GitHub, checks its SHA-256,
# copies Passerelle.app to /Applications (or ~/Applications) and opens it. No sudo.
# To uninstall, quit Passerelle and move the app to the Trash.
set -eu

fail() {
    echo "Passerelle: $1" >&2
    exit 1
}

main() {
    base="${PASSERELLE_URL:-https://github.com/ToEvenStay/passerelle/releases/latest/download}"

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

    echo "Downloading Passerelle..."
    curl -fsSL "$base/Passerelle.dmg" -o "$tmp/Passerelle.dmg" || fail "download failed."
    curl -fsSL "$base/Passerelle.dmg.sha256" -o "$tmp/Passerelle.dmg.sha256" || fail "download failed."
    (cd "$tmp" && shasum -a 256 -c Passerelle.dmg.sha256 >/dev/null 2>&1) ||
        fail "the downloaded file is damaged (checksum mismatch). Please try again."

    mkdir "$tmp/image"
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$tmp/image" "$tmp/Passerelle.dmg" ||
        fail "could not open the disk image."

    dir="${PASSERELLE_DIR:-/Applications}"
    if [ ! -w "$dir" ]; then
        dir="$HOME/Applications"
        mkdir -p "$dir"
    fi

    # Copy next to the old version first, so a failed copy never leaves you without the app.
    rm -rf "$dir/.Passerelle.new"
    ditto "$tmp/image/Passerelle.app" "$dir/.Passerelle.new" || fail "could not copy to $dir."
    pkill -f "^$dir/Passerelle.app/Contents/MacOS/passerelle" 2>/dev/null || true
    # Without a paid certificate, macOS ties permissions to one exact version and would
    # keep dead entries for the old one. Clear them, for Passerelle only, so the new one can ask.
    if [ -d "$dir/Passerelle.app" ]; then
        tccutil reset All com.toevenstay.passerelle >/dev/null 2>&1 || true
    fi
    rm -rf "$dir/Passerelle.app"
    mv "$dir/.Passerelle.new" "$dir/Passerelle.app"

    echo "Installed in $dir/Passerelle.app"
    [ -n "${PASSERELLE_NO_OPEN:-}" ] || open "$dir/Passerelle.app"
}

# Everything runs from here, so a download cut halfway executes nothing.
main
