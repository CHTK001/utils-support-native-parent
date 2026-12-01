#!/usr/bin/env bash
#
# 构建 chua_native_cmd 动态库并复制到 Maven 资源目录。
#
# 用法：
#   ./build.sh [windows|linux|darwin|auto] [x86_64|aarch64|auto] [release|debug]
#
# 示例：
#   ./build.sh windows x86_64 release
#   ./build.sh linux x86_64 release
#   ./build.sh darwin aarch64 release
#
# 产物：../resources/native/<platform>/chua_native_cmd.{dll,so,dylib}
# platform 与 NativeUtils.getPlatformDir() 保持一致。

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

OS_TYPE="${1:-auto}"
ARCH="${2:-auto}"
BUILD_MODE="${3:-release}"

detect_os() {
    case "$(uname -s)" in
        MINGW*|MSYS*|CYGWIN*) echo windows ;;
        Linux*) echo linux ;;
        Darwin*) echo darwin ;;
        *) echo unknown ;;
    esac
}

detect_arch() {
    case "$(uname -m)" in
        x86_64|amd64) echo x86_64 ;;
        aarch64|arm64) echo aarch64 ;;
        *) echo x86_64 ;;
    esac
}

[[ "$OS_TYPE" == "auto" ]] && OS_TYPE="$(detect_os)"
[[ "$ARCH" == "auto" ]] && ARCH="$(detect_arch)"

case "$OS_TYPE" in
    windows)
        [[ "$ARCH" == "x86_64" ]] || { echo "Windows 仅支持 x86_64" >&2; exit 1; }
        TARGET="x86_64-pc-windows-msvc"
        PLATFORM_DIR="windows-x86_64"
        LIB_FILE="chua_native_cmd.dll"
        ;;
    linux)
        case "$ARCH" in
            x86_64) TARGET="x86_64-unknown-linux-gnu"; PLATFORM_DIR="linux-x86_64" ;;
            aarch64) TARGET="aarch64-unknown-linux-gnu"; PLATFORM_DIR="linux-aarch64" ;;
            *) echo "Linux 不支持架构: $ARCH" >&2; exit 1 ;;
        esac
        LIB_FILE="libchua_native_cmd.so"
        ;;
    darwin)
        case "$ARCH" in
            x86_64) TARGET="x86_64-apple-darwin"; PLATFORM_DIR="darwin-x86_64" ;;
            aarch64) TARGET="aarch64-apple-darwin"; PLATFORM_DIR="darwin-aarch64" ;;
            *) echo "macOS 不支持架构: $ARCH" >&2; exit 1 ;;
        esac
        LIB_FILE="libchua_native_cmd.dylib"
        ;;
    *)
        echo "不支持的操作系统: $OS_TYPE" >&2
        exit 1
        ;;
esac

command -v cargo >/dev/null 2>&1 || { echo "未找到 cargo" >&2; exit 1; }
if ! rustup target list --installed 2>/dev/null | grep -qx "$TARGET"; then
    rustup target add "$TARGET"
fi

if [[ "$BUILD_MODE" == "release" ]]; then
    cargo build --release --target "$TARGET"
else
    cargo build --target "$TARGET"
fi

TARGET_DIR="target/$TARGET/$BUILD_MODE"
BUILT="$TARGET_DIR/$LIB_FILE"
if [[ ! -f "$BUILT" ]]; then
    echo "未找到产物: $BUILT" >&2
    ls -la "$TARGET_DIR" || true
    exit 1
fi

NATIVE_DIR="$SCRIPT_DIR/../resources/native/$PLATFORM_DIR"
mkdir -p "$NATIVE_DIR"
cp "$BUILT" "$NATIVE_DIR/"
echo "OK $BUILT -> $NATIVE_DIR/$LIB_FILE"
