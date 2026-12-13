#!/bin/bash
# Stage a committed build separately from the running window manager.
# Set a public signing fingerprint once with git config --local rift.signingIdentity <SHA1>.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD
case "$(git remote get-url origin)" in
    https://github.com/betkyss/rift|https://github.com/betkyss/rift.git|git@github.com:betkyss/rift.git) ;;
    *) echo "Expected the betkyss/rift fork" >&2; exit 1 ;;
esac
identity=$(git config --local --get rift.signingIdentity || true)
if ! [[ "$identity" =~ ^[0-9A-Fa-f]{40}$ ]] ||
   ! security find-identity -v -p codesigning | awk -v id="$identity" '
        toupper($2) == toupper(id) && /"Apple Development:/ && !/CSSMERR_/ { ok=1 }
        END { exit !ok }'; then
    echo "Select a valid Apple Development fingerprint in rift.signingIdentity" >&2
    exit 1
fi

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
# Bundle the same metadata as the executable.
otool -P "$app/Contents/MacOS/rift" | sed -n '/^<?xml/,$p' > "$app/Contents/Info.plist"
test "$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")" = io.github.betkyss.rift
test "$(plutil -extract CFBundleDisplayName raw "$app/Contents/Info.plist")" = rift
codesign --force --timestamp=none --sign "$identity" "$app"
codesign --verify --strict "$app"
# A valid code signature alone does not establish that the signing certificate
# is still trusted. Check the actual leaf certificate before staging the app.
codesign -d --extract-certificates="$work/cert-" "$app"
security verify-cert -c "$work/cert-0" -p codeSign -R ocsp -R require -q

installed="$HOME/Applications/rift.app"
if [[ -e "$installed" ]]; then
    # Ask macOS whether this update satisfies the installed app's identity.
    codesign --verify --strict "$installed"
    requirement=$(codesign -d -r- "$installed" 2>&1 | sed -n 's/^designated => //p')
    test -n "$requirement"
    codesign --verify --strict -R "=$requirement" "$app"
fi
stage=$(mktemp -d "$root/target/staged.XXXXXXXX")
mv "$app" "$stage/"
printf '%s\n' "$stage/rift.app"
