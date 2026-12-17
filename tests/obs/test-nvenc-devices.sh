#!/usr/bin/env bash
# The optional --probe mode requires a CUDA driver and at least one attached GPU.
set -euo pipefail
ulimit -c 0
here=$(cd -- "$(dirname "$0")" && pwd)
build=$(mktemp -d)
trap 'rm -rf -- "$build"' EXIT
read -ra qt <<< "$(pkg-config --cflags --libs Qt6Core)"
libs=()
if [[ $(uname -s) == Linux ]]; then
    libs+=(-ldl)
    # A library from the working directory or LD_LIBRARY_PATH must never win driver lookup.
    "${CXX:-c++}" -std=c++20 -Wall -Wextra -Werror -shared -fPIC -x c++ - -o "$build/libcuda.so.1" <<'CPP'
#include <cstdlib>
__attribute__((constructor)) static void untrusted() { std::abort(); }
CPP
fi
"${CXX:-c++}" -std=c++20 -Wall -Wextra -Werror -fPIC "$here/nvenc-devices.cpp" \
    "${qt[@]}" "${libs[@]}" -o "$build/check"
(
    cd "$build"
    LD_LIBRARY_PATH="$build${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" ./check "$@"
)
