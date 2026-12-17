#!/usr/bin/env sh
# Fetch the OpenTUI native library for this platform and print the
# OPENTUI_LIB_DIR to export before building harmus-tui.
#
# Usage: eval "$(scripts/fetch-opentui-native.sh)"   (exports OPENTUI_LIB_DIR)
#        scripts/fetch-opentui-native.sh --print     (prints the path only)

set -eu

OPENTUI_VERSION="0.9.18"

case "$(uname -s)-$(uname -m)" in
	Darwin-arm64) PLATFORM="macos-arm64" ;;
	Darwin-x86_64 | Darwin-i386) PLATFORM="macos-universal" ;;
	Linux-x86_64 | Linux-amd64) PLATFORM="linux-x64" ;;
	Linux-aarch64 | Linux-arm64) PLATFORM="linux-arm64" ;;
	*) echo "opentui-native: unsupported platform $(uname -s)-$(uname -m)" >&2; exit 1 ;;
esac

HERE="$(cd "$(dirname "$0")/.." && pwd)"
DEST="$HERE/crates/opentui-native"
LIB="$DEST/lib"

if [ ! -f "$LIB/libopentui.a" ] && [ ! -f "$LIB/libopentui.dylib" ]; then
	URL="https://github.com/anomalyco/opentui/releases/download/v${OPENTUI_VERSION}/opentui-native-v${OPENTUI_VERSION}-${PLATFORM}.zip"
	echo "fetch-opentui-native: downloading $URL" >&2
	mkdir -p "$DEST"
	curl -fsSL -o "$DEST/opentui-native.zip" "$URL"
	unzip -oq "$DEST/opentui-native.zip" -d "$LIB"
	rm -f "$DEST/opentui-native.zip"
fi

case "${1:-}" in
	--print) echo "$LIB" ;;
	*) echo "export OPENTUI_LIB_DIR=\"$LIB\"" ;;
esac
