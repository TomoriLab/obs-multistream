#!/usr/bin/env bash
set -euo pipefail
here=$(cd -- "$(dirname "$0")" && pwd)
build=$(mktemp -d)
trap 'rm -rf -- "$build"' EXIT
read -ra qt <<< "$(pkg-config --cflags --libs Qt6Network)"
"${CXX:-c++}" -std=c++20 -Wall -Wextra -Werror -fPIC "$here/resolve.cpp" \
    "$here/../../crates/obs-multistream-plugin/native/network/resolve.cpp" "${qt[@]}" -o "$build/check"
"$build/check"
