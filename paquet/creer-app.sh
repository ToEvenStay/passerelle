#!/bin/sh
# Compile Passerelle.
#
#   creer-app.sh           fabrique dist/Passerelle.dmg, signé anonymement, à distribuer
#   creer-app.sh --local   fabrique dist/Passerelle.app, signée par le certificat de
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
CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME/.cargo=/cargo${sep}--remap-path-prefix=$PWD=/passerelle" \
    cargo build --release --locked
if [ ! -f paquet/Passerelle.icns ]; then
    tmp=$(mktemp -d)
    swift paquet/icone.swift "$tmp/Passerelle.iconset"
    iconutil -c icns "$tmp/Passerelle.iconset" -o paquet/Passerelle.icns
    rm -r "$tmp"
fi

image=$(mktemp -d)
trap 'rm -rf "$image"' EXIT
app="$image/Passerelle.app"
mkdir -p dist "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/passerelle "$app/Contents/MacOS/passerelle"
cp paquet/Info.plist "$app/Contents/Info.plist"
cp -R paquet/Passerelle.icns paquet/fr.lproj paquet/en.lproj LICENSE "$app/Contents/Resources/"
codesign --force --sign "$identite" "$app"

if [ "$identite" != - ]; then
    rm -rf dist/Passerelle.app
    ditto "$app" dist/Passerelle.app
    echo "Prêt : dist/Passerelle.app"
    exit
fi

# Image disque classique : on glisse Passerelle sur le raccourci Applications.
ln -s /Applications "$image/Applications"
hdiutil create -quiet -ov -volname Passerelle -srcfolder "$image" -fs HFS+ -format UDZO dist/Passerelle.dmg
(cd dist && shasum -a 256 Passerelle.dmg > Passerelle.dmg.sha256)
echo "Prêt : dist/Passerelle.dmg"
