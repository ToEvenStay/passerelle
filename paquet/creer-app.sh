#!/bin/sh
# Compile Timonerie.
#
#   creer-app.sh           fabrique dist/Timonerie.dmg, signé anonymement, à distribuer
#   creer-app.sh --local   fabrique dist/Timonerie.app, signée par le certificat de
#                          développement de ce Mac : macOS garde alors les autorisations
#                          d'une compilation à l'autre. À ne pas distribuer, car ce
#                          certificat identifie son auteur.
set -eu
cd "$(dirname "$0")/.."
PATH="$HOME/.cargo/bin:$PATH"

identite=-
if [ "${1:-}" = "--local" ]; then
    identite=$(security find-identity -v -p codesigning | awk '/Apple Development/ { print $2; exit }')
    [ -n "$identite" ] || { echo "Aucun certificat « Apple Development » sur ce Mac." >&2; exit 1; }
fi

# Sans cela, les messages d'erreur de Rust garderaient les chemins de ce Mac.
sep=$(printf '\037')
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME/.cargo=/cargo${sep}--remap-path-prefix=$PWD=/timonerie" \
    cargo build --release --locked
if [ ! -f paquet/Timonerie.icns ]; then
    tmp=$(mktemp -d)
    swift paquet/icone.swift "$tmp/Timonerie.iconset"
    iconutil -c icns "$tmp/Timonerie.iconset" -o paquet/Timonerie.icns
    rm -r "$tmp"
fi

image=$(mktemp -d)
trap 'rm -rf "$image"' EXIT
app="$image/Timonerie.app"
mkdir -p dist "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/timonerie "$app/Contents/MacOS/timonerie"
cp paquet/Info.plist "$app/Contents/Info.plist"
cp -R paquet/Timonerie.icns paquet/fr.lproj paquet/en.lproj LICENSE "$app/Contents/Resources/"
codesign --force --sign "$identite" "$app"

if [ "$identite" != - ]; then
    rm -rf dist/Timonerie.app
    ditto "$app" dist/Timonerie.app
    echo "Prêt : dist/Timonerie.app"
    exit
fi

# Image disque classique : on glisse Timonerie sur le raccourci Applications.
ln -s /Applications "$image/Applications"
hdiutil create -quiet -ov -volname Timonerie -srcfolder "$image" -fs HFS+ -format UDZO dist/Timonerie.dmg
(cd dist && shasum -a 256 Timonerie.dmg > Timonerie.dmg.sha256)
echo "Prêt : dist/Timonerie.dmg"
