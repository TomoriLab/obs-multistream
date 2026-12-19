#!/usr/bin/env bash
set -euo pipefail
here=$(cd -- "$(dirname "$0")" && pwd)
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
read -ra qt <<< "$(pkg-config --cflags --libs Qt6Core)"
"${CXX:-c++}" -std=c++20 -O1 -g -Wall -Wextra -Werror -fPIC "${headers[@]/#-I/-isystem}" \
    "$here/vaapi-devices.cpp" "${libs[@]}" "${qt[@]}" -o "$build/devices"
"$build/devices"
