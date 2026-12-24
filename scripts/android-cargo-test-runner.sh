#!/bin/sh
set -eu

test_binary=$1
shift
remote_binary="/data/local/tmp/felrax-test-$$"
adb_bin=${ADB:-adb}

adb_command() {
    if [ -n "${ANDROID_SERIAL:-}" ]; then
        "$adb_bin" -s "$ANDROID_SERIAL" "$@"
    else
        "$adb_bin" "$@"
    fi
}

cleanup() {
    adb_command shell rm -f "$remote_binary" >/dev/null 2>&1 || true
}
trap cleanup EXIT HUP INT TERM

adb_command push "$test_binary" "$remote_binary" >/dev/null
adb_command shell chmod 700 "$remote_binary"
adb_command shell "$remote_binary" "$@"
