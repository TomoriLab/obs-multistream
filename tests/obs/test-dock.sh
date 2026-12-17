#!/usr/bin/env bash
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
native=${1:-"$here/../../crates/obs-multistream-plugin/native/presentation/dock.cpp"}
catalogs=${2:-"$here/../../i18n"}
build=$(mktemp -d)
trap 'rm -rf -- "$build"' EXIT
# Match CMake's treatment of imported SDK headers as system includes.
read -ra includes <<< "$(pkg-config --cflags-only-I Qt6Widgets Qt6Test)"
if [[ -n ${OBS_TEST_SDK:-} ]]; then
    includes+=("-I$OBS_TEST_SDK/include/obs")
else
    read -ra obs_headers <<< "$(pkg-config --cflags-only-I libobs obs-frontend-api)"
    includes+=("${obs_headers[@]}")
fi
read -ra cflags <<< "$(pkg-config --cflags-only-other Qt6Widgets Qt6Test)"
read -ra libs <<< "$(pkg-config --libs Qt6Widgets Qt6Test)"
moc="$(pkg-config --variable=libexecdir Qt6Core)/moc"
"$moc" -i "$native" -o "$build/dock.moc"
"${CXX:-c++}" -I"$build" -std=c++20 -fPIC -Wall -Wextra -Werror "${includes[@]/#-I/-isystem}" "${cflags[@]}" "$native" "$here/dock.cpp" "${libs[@]}" -o "$build/test-dock"
for lang in en ko jp; do
    QT_QPA_PLATFORM=offscreen "$build/test-dock" "$catalogs/$lang/crates/obs-multistream-plugin/native/presentation/dock.po"
done
