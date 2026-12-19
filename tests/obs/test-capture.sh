#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
build=$(mktemp -d)
trap 'rm -rf -- "$build"' EXIT
if [[ -n ${OBS_TEST_SDK:-} ]]; then
    headers=("-I$OBS_TEST_SDK/include/obs")
    libdir="$OBS_TEST_SDK/lib/$(dpkg-architecture -qDEB_HOST_MULTIARCH)"
    libs=("$libdir/libobs.so")
    export LD_LIBRARY_PATH="$libdir${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
else
    read -ra headers <<< "$(pkg-config --cflags-only-I libobs)"
    read -ra libs <<< "$(pkg-config --libs libobs)"
fi
flags=()
if [[ ${SANITIZE:-0} == 1 ]]; then
    flags=("-fsanitize=address,undefined" -fno-omit-frame-pointer -fno-sanitize-recover=all)
fi
"${CXX:-c++}" -std=c++20 -O1 -g -fPIC -Wall -Wextra -Werror -pthread \
    "${headers[@]/#-I/-isystem}" "${flags[@]}" "$here/capture.cpp" \
    "$here/../../crates/obs-multistream-plugin/native/obs/capture.cpp" \
    "${libs[@]}" -o "$build/test-capture"
"$build/test-capture"

# A second stop can reset libobs's completion event after the first callback has returned.
# Run these cases against a private socket pair and cap the test time even on a regression.
ulimit -c 0
unset DISPLAY WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
export HOME="$build" XDG_RUNTIME_DIR="$build"
read -ra platform <<< "$(pkg-config --libs wayland-client wayland-server)"
"${CXX:-c++}" -std=c++20 -O1 -g -fPIC -Wall -Wextra -Werror -pthread \
    "${headers[@]/#-I/-isystem}" "$here/stop.cpp" \
    "$here/../../crates/obs-multistream-plugin/native/obs/capture.cpp" \
    "${libs[@]}" "${platform[@]}" -o "$build/test-stop"
errors=0
for mode in single repeat failure; do
    printf 'Testing %s stop\n' "$mode"
    timeout 5s "$build/test-stop" "$mode" || errors=1
done
exit "$errors"
