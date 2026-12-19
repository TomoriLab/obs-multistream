#!/usr/bin/env bash
# Exercise the actual Apple installer only on an ephemeral, native Apple Silicon runner.
set -euo pipefail
[[ $# == 2 && $(uname -s) == Darwin && $(uname -m) == arm64 && $EUID != 0 ]] || exit 2
[[ "$GITHUB_ACTIONS" == true && "$RUNNER_ENVIRONMENT" == github-hosted ]] || exit 2
work=$(mktemp -d)
mounted=0
cleanup() {
    if [[ "$mounted" == 1 ]]; then
        hdiutil detach "$work/obs" || return 1
    fi
    rm -r -- "$work"
}
trap cleanup EXIT

bundle="$2/obs-multistream.plugin"
packages=("$1"/*.pkg)
[[ ${#packages[@]} == 1 && -f ${packages[0]} ]]
installer=${packages[0]}
pkgutil --expand-full "$installer" "$work/expanded"
relative="Library/Application Support/obs-studio/plugins/obs-multistream.plugin"
payload=("$work/expanded"/*/Payload)
[[ ${#payload[@]} == 1 && -d "${payload[0]}/$relative" ]]
diff -qr "$bundle" "${payload[0]}/$relative"
plutil -lint "$bundle/Contents/Info.plist"
codesign --verify --strict --deep "$bundle"
for file in "$bundle"/Contents/MacOS/*; do
    [[ -x "$file" && $(lipo -archs "$file") == arm64 ]]
    otool -L "$file"
done
otool -hv "$bundle/Contents/MacOS/obs-multistream" | grep -w BUNDLE
python3 - "$work/expanded/Distribution" <<'PY'
from xml.etree import ElementTree
import sys
root = ElementTree.parse(sys.argv[1])
domains = root.find("domains")
assert domains.get("enable_currentUserHome") == "true"
assert domains.get("enable_localSystem") == domains.get("enable_anywhere") == "false"
assert root.find("options").get("hostArchitectures") == "arm64"
PY

# A pull request can validate the payload without installing anything in the runner's home.
if [[ "$GITHUB_EVENT_NAME" != pull_request ]]; then
    [[ ! -e "$HOME/$relative" && ! -L "$HOME/$relative" ]]
    /usr/sbin/installer -pkg "$installer" -target CurrentUserHomeDirectory
    diff -qr "$bundle" "$HOME/$relative"
    bundle="$HOME/$relative"
    [[ -O "$bundle" && -x "$bundle/Contents/MacOS/obs-multistream-settings" ]]
    codesign --verify --deep --strict "$bundle"
fi

# Mirror the host's executable-to-Frameworks relationship without launching the GUI.
image=OBS-Studio-33.0.3-macOS-Apple.dmg
curl --fail --silent --show-error --location --proto '=https' --max-time 360 --retry 3 \
    "https://github.com/obsproject/obs-studio/releases/download/33.0.3/$image" -o "$work/obs.dmg"
echo "92212873b6f84c54285203cac3f846590ac00dfad76b312cf266100ff5edf0c8  $work/obs.dmg" | shasum -a 256 -c -
mkdir "$work/obs"
hdiutil attach -nobrowse -readonly -mountpoint "$work/obs" "$work/obs.dmg"
mounted=1
contents="$work/Host.app/Contents"
mkdir -p "$contents/MacOS"
test -d "$work/obs/OBS.app/Contents/Frameworks"
ln -s "$work/obs/OBS.app/Contents/Frameworks" "$contents/Frameworks"
xcrun clang -arch arm64 -fobjc-arc -framework Foundation -Wl,-rpath,@executable_path/../Frameworks \
    tests/packaging/macos_loader.m -o "$contents/MacOS/check"
unset DYLD_FRAMEWORK_PATH DYLD_LIBRARY_PATH DYLD_FALLBACK_LIBRARY_PATH
"$contents/MacOS/check" "$bundle"
