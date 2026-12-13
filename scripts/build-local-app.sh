#!/bin/bash
# Build the committed fork into a fresh staging directory. Install separately
# so the currently running manager and its Accessibility grant stay intact.
set -euo pipefail
: "${RIFT_SIGNING_IDENTITY:?Set RIFT_SIGNING_IDENTITY to a local signing identity}"
cd "$(dirname "$0")/.."
root=$PWD
mkdir -p "$root/target"
work=$(mktemp -d "$root/target/packaging.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
git archive HEAD | tar -xf - -C "$work"
cd "$work"
plutil -replace CFBundleIdentifier -string io.github.betkyss.rift assets/Info.plist
plutil -replace CFBundleName -string rift assets/Info.plist
plutil -replace CFBundleDisplayName -string rift assets/Info.plist

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target/local}"
cargo build --locked --release --bin rift
app="$work/assemblies/rift.app"
mkdir -p "$app/Contents/MacOS"
cp "$CARGO_TARGET_DIR/release/rift" "$app/Contents/MacOS/rift"
# Use exactly the metadata that the running executable will advertise.
otool -P "$app/Contents/MacOS/rift" | sed -n '/^<?xml/,$p' > "$app/Contents/Info.plist"
test "$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")" = io.github.betkyss.rift
test "$(plutil -extract CFBundleDisplayName raw "$app/Contents/Info.plist")" = rift
codesign --force --timestamp=none --sign "$RIFT_SIGNING_IDENTITY" "$app"
codesign --verify --strict "$app"
stage=$(mktemp -d "$root/target/staged.XXXXXXXX")
mv "$app" "$stage/"
printf '%s\n' "$stage/rift.app"
