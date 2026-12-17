#!/usr/bin/env bash
# The daemon receives a disposable home, no inherited login credentials, and no bus activation.
set -euo pipefail
cd "$(dirname "$0")/../.."
test_binary=$(cargo test --locked -p obs-multistream-credentials --test linux_store --no-run --message-format=json |
    jq -r 'select(.target.name == "linux_store" and .executable != null) | .executable')
test -x "$test_binary"
sandbox=$(mktemp -d)
trap 'rm -rf -- "$sandbox"' EXIT

env -i HOME="$sandbox" XDG_RUNTIME_DIR="$sandbox" XDG_DATA_HOME="$sandbox/data" \
    XDG_CONFIG_HOME="$sandbox/config" XDG_CACHE_HOME="$sandbox/cache" \
    OBS_MULTISTREAM_TEST_BUS="$sandbox" DBUS_SESSION_BUS_ADDRESS="unix:path=$sandbox/bus" \
    PATH=/usr/bin:/bin LANG=C.UTF-8 /bin/bash -s -- "$test_binary" <<'SESSION'
set -euo pipefail
cd "$HOME"
touch isolated-test
mkdir -m 700 -p data config cache daemon
cat > bus.conf <<'BUS'
<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=.</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*"/>
    <allow receive_sender="*"/>
    <allow own="*"/>
  </policy>
</busconfig>
BUS
dbus-daemon --config-file=bus.conf --address="$DBUS_SESSION_BUS_ADDRESS" --nofork &
bus=$!
keyring=
cleanup() {
    if [[ -n "$keyring" ]]; then
        kill "$keyring" 2>/dev/null || true
        wait "$keyring" || true
    fi
    kill "$bus" 2>/dev/null || true
    wait "$bus" || true
}
trap cleanup EXIT
for _ in {1..100}; do [[ -S bus ]] && break; sleep 0.05; done
test -S bus
scenario() {
    OBS_MULTISTREAM_TEST_MODE="$1" timeout 20s "$binary" --ignored --exact private_secret_service
}
binary=$1
scenario empty
gnome-keyring-daemon --foreground --unlock --components=secrets -C "$HOME/daemon" <<< 'disposable-test-vault' &
keyring=$!
timeout 10s gdbus wait --session org.freedesktop.secrets
scenario write
scenario read
scenario delete
scenario write
service=(gdbus call --session --dest org.freedesktop.secrets --object-path /org/freedesktop/secrets)
"${service[@]}" --method org.freedesktop.Secret.Service.Lock "['/org/freedesktop/secrets/collection/login']"
scenario locked
SESSION
