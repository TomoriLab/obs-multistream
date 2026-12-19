#!/usr/bin/env bash
# Inspect the finished RPM without running installation scripts or modifying the RPM database.
set -euo pipefail

fail() {
    printf '%s\n' "$*" >&2
    exit 1
}

[[ $# == 2 ]] || fail "Usage: $0 <archive.rpm> <portable obs-multistream directory>"
archive=$1
bundle=$2
work=$(mktemp -d /tmp/obs-multistream-rpm.XXXXXXXX)
trap 'rm -rf -- "$work"' EXIT

mkdir -m 700 "$work/rpmdb"

# RPM expands macros even in input paths. Supply the package as a file descriptor.
query_package() {
    HOME="$work" XDG_CONFIG_HOME="$work" rpm --noplugins --dbpath "$work/rpmdb" -qp "$@" - < "$archive"
}

read -r version release arch libdir multiarch min_obs next_obs < <(python3 -B - <<'PY'
from scripts.packaging.templates import values, workspace_version
fields = values(workspace_version())
print(*(fields[key] for key in (
    "VERSION", "RELEASE", "ARCH", "RPM_LIBDIR", "MULTIARCH", "MIN_RPM_OBS", "NEXT_OBS",
)))
PY
)
identity=$(query_package --qf '%{NAME} %{VERSION}-%{RELEASE} %{ARCH}')
[[ $identity == "obs-multistream $version-$release $arch" ]] || fail "Wrong RPM metadata: $identity"
[[ $arch == "$(uname -m)" && $libdir == /usr/lib64 ]] || fail "Expected a native lib64 package"
for check in --scripts --triggers --filetriggers; do
    scripts=$(query_package "$check")
    [[ -z $scripts ]] || fail "Unexpected RPM scriptlets: $check"
done
requires=$(query_package --requires)
for requirement in "obs-studio >= $min_obs" "obs-studio < $next_obs" \
    'libobs.so.30()(64bit)' 'libobs-frontend-api.so.30()(64bit)' \
    'libQt6Widgets.so.6()(64bit)' 'libxkbcommon.so.0()(64bit)' 'libvulkan.so.1()(64bit)'; do
    grep -Fxq "$requirement" <<< "$requires" || fail "Missing RPM requirement: $requirement"
done

plugins="${libdir#/}/obs-modules/plugins"
data=usr/share/obs/obs-modules/plugins/obs-multistream
mkdir -p "$work/actual" "$work/expected/$plugins" "$work/expected/$data"
cp "$bundle/obs-multistream.so" "$bundle/obs-multistream-settings" "$work/expected/$plugins/"
cp -R "$bundle/data/." "$work/expected/$data/"
HOME="$work" XDG_CONFIG_HOME="$work" rpm2cpio < "$archive" | (
    cd "$work/actual"
    cpio -id --quiet --no-absolute-filenames --no-preserve-owner
)
diff --recursive --brief --no-dereference "$work/expected" "$work/actual"
for binary in obs-multistream.so obs-multistream-settings; do
    [[ $(stat -c '%a' "$work/actual/$plugins/$binary") == 755 ]] || fail "Wrong mode for $binary"
done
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
