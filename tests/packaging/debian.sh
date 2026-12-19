#!/usr/bin/env bash
# Compare the native package with the extracted portable bundle without installing either.
set -euo pipefail

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

[[ $# == 2 ]] || fail "Usage: $0 <archive.deb> <portable obs-multistream directory>"
archive=$1
bundle=$2
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT

dpkg-deb --control "$archive" "$work/control"
[[ $(ls -A "$work/control") == control ]] || fail "Unexpected maintainer scripts or control files"
read -r version arch multiarch < <(python3 -B - <<'PY'
from scripts.packaging.templates import values, workspace_version
fields = values(workspace_version())
print(fields["VERSION"], fields["DEB_ARCH"], fields["MULTIARCH"])
PY
)
[[ $(dpkg-deb --field "$archive" Package) == obs-multistream ]] || fail "Wrong package name"
[[ $(dpkg-deb --field "$archive" Version) == "$version" ]] || fail "Wrong package version"
[[ $(dpkg-deb --field "$archive" Architecture) == "$arch" ]] || fail "Wrong package architecture"
[[ $arch == "$(dpkg --print-architecture)" ]] || fail "Expected a native Debian package"
depends=$(dpkg-deb --field "$archive" Depends)
for dependency in 'obs-studio (>= 33.0.3)' 'obs-studio (>= 1:33.0.3)' libc6 libqt6widgets6 libxkbcommon0 libvulkan1; do
    [[ $depends == *"$dependency"* ]] || fail "Missing dependency: $dependency"
done

plugins="usr/lib/$multiarch/obs-modules/plugins"
data=usr/share/obs/obs-modules/plugins/obs-multistream
docs=usr/share/doc/obs-multistream
mkdir -p "$work/expected/$plugins" "$work/expected/$data" "$work/expected/$docs"
cp "$bundle/obs-multistream.so" "$bundle/obs-multistream-settings" "$work/expected/$plugins/"
cp -R "$bundle/data/." "$work/expected/$data/"
for notice in SOURCE.txt THIRD_PARTY.md LICENSE GPL-3.0.txt THIRD_PARTY_LICENSES.txt; do
    cat "$bundle/data/$notice"
    printf '\n'
done > "$work/expected/$docs/copyright"

dpkg-deb --extract "$archive" "$work/actual"
diff --recursive --brief --no-dereference "$work/expected" "$work/actual"
[[ -x "$work/actual/$plugins/obs-multistream-settings" ]] || fail "Settings helper is not executable"
IFS=: read -ra prefixes <<< "${CMAKE_PREFIX_PATH:-}"
sdk_paths=""
for prefix in "${prefixes[@]}"; do
    if [[ -n $prefix ]]; then
        sdk_paths+="${sdk_paths:+:}${prefix}/lib/$multiarch"
    fi
done
if [[ -n $sdk_paths ]]; then
    export LD_LIBRARY_PATH="$sdk_paths${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
python3 tests/obs/load.py --check-abi "$work/actual/$plugins/obs-multistream.so"
