#!/bin/bash
set -euo pipefail

folder=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
target=(-d)

usage() {
    printf 'Usage: %s [--serial <ADB serial>] [-- <additional scrcpy switches>]\n' "$0"
}

while (( $# )); do
    case "$1" in
        --serial)
            if (( $# < 2 )) || [[ -z "$2" ]]; then usage >&2; exit 2; fi
            target=(-s "$2")
            shift 2 ;;
        --) shift; break ;;
        -h|--help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done

case "$(uname -m)" in
    arm64) client="$folder/bin/scrcpy-arm64" ;;
    x86_64) client="$folder/bin/scrcpy-x86_64" ;;
    *) printf 'This folder bundles scrcpy for Apple Silicon and Intel macOS.\n' >&2; exit 2 ;;
esac
export ADB="$folder/bin/adb"
export SCRCPY_SERVER_PATH="$folder/bin/scrcpy-server"

if ! "$ADB" "${target[@]}" get-state >/dev/null; then
    printf 'Connect an authorized Pixel over USB, or specify an already paired wireless ADB serial.\n' >&2
    exit 1
fi

exec "$client" "${target[@]}" --display-id=0 --no-audio \
    --video-encoder=c2.android.avc.encoder --render-driver=software \
    --max-size=1280 --max-fps=15 --window-title="Pixel 7 - Software Mirror" "$@"
