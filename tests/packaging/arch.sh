#!/usr/bin/env bash
# Inspect the Arch package with an empty pacman database and no installation.
set -euo pipefail
export LC_ALL=C

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

[[ $# == 2 ]] || fail "Usage: $0 <archive.pkg.tar.zst> <portable obs-multistream directory>"
archive=$1
bundle=$2
arch=$(uname -m)
[[ $arch == x86_64 || $arch == aarch64 ]] || fail "Unsupported Arch package host: $arch"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/db" "$work/actual"
pacman --config /dev/null --dbpath "$work/db" -Qip "$archive"
version=$(python3 -B -c 'from scripts.packaging.templates import workspace_version; print(workspace_version())')
info=$(bsdtar -xOf "$archive" .PKGINFO)
for field in 'pkgname = obs-multistream' "pkgver = $version-1" "arch = $arch" \
    'license = Apache-2.0 AND GPL-3.0-only' 'depend = obs-studio>=33.0.3' 'depend = obs-studio<34' \
    'depend = qt6-base' 'depend = libxkbcommon-x11' 'depend = vulkan-icd-loader'; do
    grep -Fxq "$field" <<< "$info" || fail "Missing Arch package field: $field"
done

plugins=usr/lib/obs-modules/plugins
data=usr/share/obs/obs-modules/plugins/obs-multistream
licenses=usr/share/licenses/obs-multistream
mkdir -p "$work/expected/$plugins" "$work/expected/$data" "$work/expected/$licenses"
cp "$bundle/obs-multistream.so" "$bundle/obs-multistream-settings" "$work/expected/$plugins/"
cp -R "$bundle/data/." "$work/expected/$data/"
cp "$bundle/data/"{LICENSE,GPL-3.0.txt,THIRD_PARTY_LICENSES.txt} "$work/expected/$licenses/"

# Check every member, including duplicates, before extracting any paths or loading code.
{
    printf '%s\n' .BUILDINFO .MTREE .PKGINFO
    find "$work/expected" -mindepth 1 -printf '%P\n'
} | sort > "$work/manifest"
bsdtar -tf "$archive" | sed 's|/$||' | sort > "$work/members"
diff -u "$work/manifest" "$work/members"
bsdtar -xf "$archive" --no-same-owner -C "$work/actual"
[[ -z $(find "$work/actual" ! -type d ! -type f -print -quit) ]] || fail "Unexpected file type"
diff --recursive --brief --no-dereference "$work/expected/usr" "$work/actual/usr"
for binary in obs-multistream.so obs-multistream-settings; do
    [[ $(stat -c '%a' "$work/actual/$plugins/$binary") == 755 ]] || fail "Wrong mode for $binary"
done
if [[ -n ${CMAKE_PREFIX_PATH:-} ]]; then
    export LD_LIBRARY_PATH="$CMAKE_PREFIX_PATH/lib/$arch-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
python3 tests/obs/load.py --check-abi "$work/actual/$plugins/obs-multistream.so"
