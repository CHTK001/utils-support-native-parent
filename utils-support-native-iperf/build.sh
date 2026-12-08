#!/usr/bin/env bash
#
# Build the iPerf C bridge (chuaiperf) for Linux / macOS.
#
#   ./build.sh                       # 自动获取 iperf 3.16 源码后构建当前平台
#   ./build.sh --iperf /path/src     # 使用已有 iperf 源码目录（src/*.c + *.h 同级）
#   ./build.sh --clean               # 删除已放入 native/<platform>/ 的产物
#   ./build.sh --offline             # 不自动下载（必须 --iperf）
#
# Output:
#   src/main/resources/native/linux-x86_64/libchuaiperf.so
#   src/main/resources/native/darwin-<arch>/libchuaiperf.dylib
set -euo pipefail

NAME="chuaiperf"
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
SRC="$ROOT/src/main/c/iperf"
RES="$ROOT/src/main/resources/native"

OPTION_IPERF=""
OPTION_CLEAN=0
OPTION_OFFLINE=0
BUILD_OS=""
BUILD_ARCH=""

usage() {
  echo "Usage: ./build.sh [options] [os [arch]]"
  echo "  --iperf DIR   iperf 源码 checkout 目录（含 src/）"
  echo "  --clean       remove generated native/<platform>/ libraries"
  echo "  --offline     never download iperf source (requires --iperf)"
  echo "  os arch       覆盖目标平台（如 darwin x86_64 交叉编译）"
  echo "  -h, --help    show this help"
}

while [ $# -gt 0 ]; do
  case "$1" in
    --iperf)
      [ $# -ge 2 ] || { echo "missing --iperf path" >&2; exit 2; }
      OPTION_IPERF="$2"; shift 2 ;;
    --iperf=*)
      OPTION_IPERF="${1#--iperf=}"; shift ;;
    --clean)
      OPTION_CLEAN=1; shift ;;
    --offline)
      OPTION_OFFLINE=1; shift ;;
    -h|--help)
      usage; exit 0 ;;
    *)
      # 位置参数：os arch（CI 矩阵用），多余的按未知参数报错
      if [ -z "$BUILD_OS" ]; then
        BUILD_OS="$1"
      elif [ -z "$BUILD_ARCH" ]; then
        BUILD_ARCH="$1"
      else
        echo "unknown argument: $1" >&2; usage; exit 2
      fi
      shift ;;
  esac
done

if [ "$OPTION_CLEAN" -eq 1 ]; then
  echo "== remove generated native libraries =="
  shopt -s nullglob
  for d in "$RES"/iperf/*; do
    if [ -d "$d" ] && { [ -f "$d/libchuaiperf.so" ] || [ -f "$d/libchuaiperf.dylib" ] || [ -f "$d/chuaiperf.dll" ]; }; then
      rm -rf "$d"
      echo "removed: $d"
    fi
  done
  shopt -u nullglob
  exit 0
fi

# ------------------------------------------------------------
# platform
# ------------------------------------------------------------
if [ -n "$BUILD_OS" ]; then
  case "$BUILD_OS" in
    linux)   PLATFORM="linux" ;;
    darwin)  PLATFORM="darwin" ;;
    windows) PLATFORM="windows" ;;
    *)       echo "unsupported build os: $BUILD_OS" >&2; exit 2 ;;
  esac
else
  case "$(uname -s)" in
    Linux*)  PLATFORM="linux" ;;
    Darwin*) PLATFORM="darwin" ;;
    CYGWIN*|MINGW*|MSYS*) PLATFORM="windows" ;;
    *)       PLATFORM="unknown" ;;
  esac
fi

if [ -n "$BUILD_ARCH" ]; then
  MACHINE="$BUILD_ARCH"
else
  MACHINE="${MACHINE:-$(uname -m)}"
fi

case "$MACHINE" in
  x86_64|amd64) ARCH="x86_64" ;;
  aarch64|arm64) ARCH="aarch64" ;;
  *) ARCH="$MACHINE" ;;
esac

PLATFORM_DIR="${PLATFORM}-${ARCH}"
# 输出路径与 IperfBridge 资源根 /native/iperf/<platformDir>/ 对齐
TARGET_DIR="$RES/iperf/$PLATFORM_DIR"
echo "platform: $PLATFORM / $MACHINE / $ARCH"

# ------------------------------------------------------------
# iperf source
# ------------------------------------------------------------
IPERF_SRC="unknown"

if [ -n "$OPTION_IPERF" ]; then
  if [ -f "$OPTION_IPERF/src/iperf_api.h" ]; then
    IPERF_SRC="$OPTION_IPERF"
  else
    echo "not an iperf source checkout: missing $OPTION_IPERF/src/iperf_api.h" >&2
    exit 1
  fi
fi

if [ "$IPERF_SRC" = "unknown" ]; then
  WORKDIR="$(mktemp -d)"
  # 必须用 release 资产：git archive 的源码包只有 iperf_config.h.in
  # 模板，连 configure 脚本都没有，跑不了生成 iperf_config.h
  URL="https://github.com/esnet/iperf/releases/download/3.16/iperf-3.16.tar.gz"
  echo "downloading $URL ..."
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL --max-time 300 --retry 3 --retry-delay 2 \
      -o "$WORKDIR/iperf.tgz" "$URL" || {
      echo "curl download failed (rc=$?); see https://github.com/esnet/iperf/releases" >&2
      ls -la "$WORKDIR" >&2
      exit 1
    }
  elif command -v wget >/dev/null 2>&1; then
    wget -q --timeout=300 --tries=3 -O "$WORKDIR/iperf.tgz" "$URL" || {
      echo "wget download failed (rc=$?)" >&2
      exit 1
    }
  else
    echo "curl/wget 均不可用，请用 --iperf 指定源码" >&2
    exit 1
  fi
  tar -xzf "$WORKDIR/iperf.tgz" -C "$WORKDIR" || {
    echo "tar extract failed (rc=$?)" >&2
    exit 1
  }
  IPERF_SRC="$WORKDIR/iperf-3.16"
  echo "iperf source: $IPERF_SRC"
fi

if [ ! -f "$IPERF_SRC/src/iperf_api.h" ]; then
  echo "iperf_api.h not found under $IPERF_SRC/src" >&2
  exit 1
fi

# ------------------------------------------------------------
# iperf_config.h：git archive / release tarball 都不含 configure
# 生成物，iperf.h 无条件 #include "iperf_config.h"。用源码自带的
# ./configure 生成：windows 交叉编译时带 --host 走 mingw 探测。
# ------------------------------------------------------------
if [ ! -f "$IPERF_SRC/src/iperf_config.h" ]; then
  echo "generating iperf_config.h via ./configure ..."
  # --without-openssl / --without-sctp 两边都要：macOS runner 的 OpenSSL
  # 头不在默认 include 路径，configure 一旦探测到库就定义 HAVE_SSL，
  # iperf.h 会无条件 #include <openssl/bio.h> 直接编译失败
  if [ "$PLATFORM" = "windows" ]; then
    ( cd "$IPERF_SRC" && CC="${CC:-x86_64-w64-mingw32-gcc}" \
        ./configure --host=x86_64-w64-mingw32 \
        --without-openssl --without-sctp >"$IPERF_SRC/configure.log" 2>&1 ) \
      || { echo "configure failed; tail of configure.log:" >&2; \
           tail -40 "$IPERF_SRC/configure.log" >&2 || true; \
           cp -f "$IPERF_SRC/configure.log" "$SRC/iperf-configure.log" 2>/dev/null || true; \
           cp -f "$IPERF_SRC/config.log" "$SRC/iperf-config.log" 2>/dev/null || true; \
           exit 1; }
  else
    ( cd "$IPERF_SRC" && ./configure \
        --without-openssl --without-sctp >"$IPERF_SRC/configure.log" 2>&1 ) \
      || { echo "configure failed; tail of configure.log:" >&2; \
           tail -40 "$IPERF_SRC/configure.log" >&2 || true; \
           cp -f "$IPERF_SRC/configure.log" "$SRC/iperf-configure.log" 2>/dev/null || true; \
           cp -f "$IPERF_SRC/config.log" "$SRC/iperf-config.log" 2>/dev/null || true; \
           exit 1; }
  fi
  [ -f "$IPERF_SRC/src/iperf_config.h" ] \
    || { echo "configure did not produce src/iperf_config.h" >&2; exit 1; }
  echo "iperf_config.h generated"
fi

# ------------------------------------------------------------
# compile
# ------------------------------------------------------------
ARCH_FLAG=""
if [ "$PLATFORM" = "linux" ]; then
  CC="${CC:-gcc}"
  SHARED_FLAG="-shared -fPIC"
  SHARED_PREFIX="lib"
  SHARED_EXT="so"
  EXTRA_LIBS="-lpthread -lm"
elif [ "$PLATFORM" = "darwin" ]; then
  CC="${CC:-clang}"
  SHARED_FLAG="-dynamiclib -fPIC"
  SHARED_PREFIX="lib"
  SHARED_EXT="dylib"
  EXTRA_LIBS="-lpthread -lm"
  # 交叉编译（如 arm64 主机编 x86_64）：clang -arch 显式指定目标架构。
  # 注意苹果工具链叫 arm64 不叫 aarch64，目录名保持 aarch64（JNA 约定）。
  ARCH_FLAG="-arch $ARCH"
  [ "$ARCH" = "aarch64" ] && ARCH_FLAG="-arch arm64"
elif [ "$PLATFORM" = "windows" ]; then
  # Windows 腿在 Linux runner 上用 mingw 交叉编译（MSVC 无法编译 iperf
  # 的 POSIX 源码；mingw 自带 pthread 与 winsock 头）
  CC="${CC:-x86_64-w64-mingw32-gcc}"
  SHARED_FLAG="-shared -O2 -std=gnu11 -D_WIN32_WINNT=0x0601"
  SHARED_PREFIX=""
  SHARED_EXT="dll"
  EXTRA_LIBS="-lws2_32 -lwsock32 -Wl,-Bstatic -lwinpthread -Wl,-Bdynamic -lm"
else
  echo "unsupported platform: $PLATFORM" >&2
  exit 1
fi

SHARED_OUT="$TARGET_DIR/${SHARED_PREFIX}${NAME}.${SHARED_EXT}"
mkdir -p "$TARGET_DIR"

# iperf 自带 t_*.c 是单元测试（每个都有自己的 main），与 libiperf
# 一起链接会 multiple definition of main，必须排除
IPERF_CS=$(ls "$IPERF_SRC/src"/*.c | grep -v '/t_[a-z]*\.c$' || true)
echo "compiler: $CC"
echo "iperf sources: $(echo "$IPERF_CS" | wc -l) files"

(
  cd "$SRC"
  $CC $ARCH_FLAG $SHARED_FLAG -O2 -std=gnu11 \
    -I"$IPERF_SRC/src" \
    -o "$SHARED_OUT" \
    chuaiperf.c \
    $IPERF_CS \
    $EXTRA_LIBS
) 2>"$SRC/compile.log" || {
  echo "compile failed; see $SRC/compile.log" >&2
  tail -60 "$SRC/compile.log" >&2
  exit 1
}

chmod +x "$SHARED_OUT"
echo "artifact: $SHARED_OUT"
ls -la "$SHARED_OUT"

if [ "$PLATFORM" = "linux" ]; then
  command -v ldd >/dev/null 2>&1 && ldd "$SHARED_OUT" || true
elif [ "$PLATFORM" = "darwin" ]; then
  command -v otool >/dev/null 2>&1 && otool -L "$SHARED_OUT" || true
fi

echo "done"