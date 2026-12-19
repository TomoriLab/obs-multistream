#!/usr/bin/env bash
# Start only disposable test processes; all external IP routing is disabled.
set -euo pipefail
cd "$(dirname "$0")/../.."
case "${1:-}" in
    appearance) script="tests/settings/appearance.py"; shift ;;
    load|loopback|isolation|srt-stop|cancel-cycles|cycles|benchmark|endurance|hardware|keychain|pressure|native-settings) script="tests/obs/$1.py"; shift ;;
    *) printf '%s\n' 'Expected a native test name.' >&2; exit 2 ;;
esac
root=(bwrap --die-with-parent --unshare-net --ro-bind / / --dev-bind /dev /dev --proc /proc --tmpfs /tmp --dir /tmp/home)
path=/usr/bin:/bin
libs=
if [[ -n ${OBS_TEST_SYSROOT:-} ]]; then
    root+=(--ro-bind "$OBS_TEST_SYSROOT" /tmp/sysroot)
    path=/tmp/sysroot/usr/bin:$path
    libs=/tmp/sysroot/usr/lib/$(dpkg-architecture -qDEB_HOST_MULTIARCH)
fi
if [[ -n ${OBS_TEST_RESULTS:-} ]]; then
    mkdir -p -- "$OBS_TEST_RESULTS"
    root+=(--bind "$OBS_TEST_RESULTS" /tmp/results)
fi
launcher=(xvfb-run -a -s '-screen 0 1600x1050x24' dbus-run-session --)
case "$script" in
    */native-settings.py|*/pressure.py|*/endurance.py) launcher=() ;;
esac
exec "${root[@]}" -- env -i PATH="$path" LD_LIBRARY_PATH="$libs" HOME=/tmp/home \
     LANG=C.UTF-8 OMS_ISOLATED=1 PYTHONDONTWRITEBYTECODE=1 \
     "${launcher[@]}" /usr/bin/python3 "$script" "$@"
