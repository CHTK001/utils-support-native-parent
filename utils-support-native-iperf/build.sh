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
# JNA 的 Windows 平台目录名是 win32-*（win32-x86_64），与构建内部名
# windows 不同；映射后再拼输出路径，与 IperfBridge 资源根
# /native/iperf/<platformDir>/ 对齐。
if [ "$PLATFORM" = "windows" ]; then
  PLATFORM_DIR="win32-${ARCH}"
fi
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
  if [ "$PLATFORM" = "windows" ]; then
    # Windows 腿不跑 configure：mingw 交叉环境下 autoconf 的编译探测
    # 实测连续三轮在同一检查点无声死亡（configure.log 连尾部错误都没有），
    # 改为从模板确定性生成。mingw-w64（UCRT，gcc 12+）具备的宏：
    #   getline / inttypes / poll / pthread / stdatomic / stdint /
    #   stdio / stdlib / string / sys-socket / sys-stat / sys-types / unistd
    # Linux 专属宏（linux/tcp、sctp、sendfile、daemon、clock_gettime 等）
    # 保持 undef，走 iperf 源码自带的降级分支。
    echo "generating iperf_config.h from template (mingw, no autoconf) ..."
    sed -e 's/^#undef HAVE_GETLINE$/#define HAVE_GETLINE 1/' \
        -e 's/^#undef HAVE_INTTYPES_H$/#define HAVE_INTTYPES_H 1/' \
        -e 's/^#undef HAVE_POLL_H$/#define HAVE_POLL_H 1/' \
        -e 's/^#undef HAVE_PTHREAD$/#define HAVE_PTHREAD 1/' \
        -e 's/^#undef HAVE_STDATOMIC_H$/#define HAVE_STDATOMIC_H 1/' \
        -e 's/^#undef HAVE_STDINT_H$/#define HAVE_STDINT_H 1/' \
        -e 's/^#undef HAVE_STDIO_H$/#define HAVE_STDIO_H 1/' \
        -e 's/^#undef HAVE_STDLIB_H$/#define HAVE_STDLIB_H 1/' \
        -e 's/^#undef HAVE_STRING_H$/#define HAVE_STRING_H 1/' \
        -e 's/^#undef HAVE_SYS_SOCKET_H$/#define HAVE_SYS_SOCKET_H 1/' \
        -e 's/^#undef HAVE_SYS_STAT_H$/#define HAVE_SYS_STAT_H 1/' \
        -e 's/^#undef HAVE_SYS_TYPES_H$/#define HAVE_SYS_TYPES_H 1/' \
        -e 's/^#undef HAVE_UNISTD_H$/#define HAVE_UNISTD_H 1/' \
        "$IPERF_SRC/src/iperf_config.h.in" > "$IPERF_SRC/src/iperf_config.h" \
      || { echo "sed template failed" >&2; exit 1; }
    grep -c '^#define HAVE_' "$IPERF_SRC/src/iperf_config.h" \
      | grep -q '^13$' || { echo "unexpected macro count" >&2; exit 1; }
    # version.h 同为 configure 生成物（iperf_locale.c 引用 IPERF_VERSION）
    sed -e 's/@PACKAGE_VERSION@/3.16/' "$IPERF_SRC/src/version.h.in" \
      > "$IPERF_SRC/src/version.h" || { echo "sed version.h failed" >&2; exit 1; }
    # PACKAGE_STRING 由 autoconf 写入 config.h，跳过 configure 后需手动补
    # （iperf_locale.c:250 无条件使用）
    printf '\n#define PACKAGE_STRING "iperf 3.16"\n' \
      >> "$IPERF_SRC/src/iperf_config.h" || { echo "append PACKAGE_STRING failed" >&2; exit 1; }
    # uint 是 BSD 类型（sys/types.h 提供），mingw 没有；iperf.h:388-390
    # 无条件使用。mingw 不会与之冲突，CI 会验证。
    printf '\ntypedef unsigned int uint;\n' \
      >> "$IPERF_SRC/src/iperf_config.h" || { echo "append uint typedef failed" >&2; exit 1; }
    # SIGPIPE 在 Windows 不存在；main.c:153 无条件 signal(SIGPIPE, SIG_IGN)。
    # Windows socket 写错误走 WSAECONNRESET 而非信号，该调用惰性无害。
    printf '\n#define SIGPIPE 13\n' \
      >> "$IPERF_SRC/src/iperf_config.h" || { echo "append SIGPIPE failed" >&2; exit 1; }
    # SIGHUP 在 Windows 不存在（iperf_util.c daemon fallback 用）；
    # 随 HAVE_DAEMON 一并跳过该分支，宏保留以防别处引用
    printf '\n#define SIGHUP 1\n' \
      >> "$IPERF_SRC/src/iperf_config.h" || { echo "append SIGHUP failed" >&2; exit 1; }
    # 定义 HAVE_DAEMON 跳过 iperf_util.c 的 fork/setsid fallback
    # 实现（Windows 无 fork），daemon() 本身给 no-op stub：桥接只跑
    # 客户端角色，守护进程化路径不会执行。
    printf '\n#define HAVE_DAEMON 1\n' \
      >> "$IPERF_SRC/src/iperf_config.h" || { echo "append HAVE_DAEMON failed" >&2; exit 1; }
    printf '\n#ifdef _WIN32\n#ifndef CHUA_CONFIG_EXTRAS\n#define CHUA_CONFIG_EXTRAS\nstatic inline int chua_daemon(int a, int b) { (void) a; (void) b; return 0; }\n#define daemon(a, b) chua_daemon(a, b)\n#endif\n#endif\n' \
      >> "$IPERF_SRC/src/iperf_config.h" || { echo "append daemon stub failed" >&2; exit 1; }
    printf '\n#ifdef _WIN32\n#ifndef CHUA_COMPAT_EXTRAS\n#define CHUA_COMPAT_EXTRAS\n#include <sys/types.h>\n#include <stdio.h>\n/* htonll/ntohll：portable_endian.h 的 __WINDOWS__ 分支在 mingw 下未生效，\n * 补字节序宏（x86_64 小端，网络序需交换）。 */\n#define htonll(x) ((((unsigned long long)htonl(x)) << 32) + htonl((unsigned long long)(x) >> 32))\n#define ntohll(x) ((((unsigned long long)ntohl(x)) << 32) + ntohl((unsigned long long)(x) >> 32))\n/* getline/kill：mingw 不提供，实现见 shims/chua_compat.c（仅 Windows 腿编译） */\nssize_t chua_getline(char **lineptr, size_t *n, FILE *stream);\nint chua_kill(pid_t pid, int sig);\n#define getline(lineptr, n, stream) chua_getline(lineptr, n, stream)\n#define kill(pid, sig) chua_kill(pid, sig)\n#endif\n#endif\n' \
      >> "$IPERF_SRC/src/iperf_config.h" || { echo "append compat extras failed" >&2; exit 1; }
    echo "iperf_config.h + version.h generated (template)"
  else
    echo "generating iperf_config.h via ./configure ..."
    # --without-openssl / --without-sctp：macOS runner 的 OpenSSL 头不在
    # 默认 include 路径，configure 一旦探测到库就定义 HAVE_SSL，
    # iperf.h 会无条件 #include <openssl/bio.h> 直接编译失败
    ( cd "$IPERF_SRC" && ./configure \
        --without-openssl --without-sctp >"$IPERF_SRC/configure.log" 2>&1 ) \
      || { echo "configure failed; tail of configure.log:" >&2; \
           tail -40 "$IPERF_SRC/configure.log" >&2 || true; \
           cp -f "$IPERF_SRC/configure.log" "$SRC/iperf-configure.log" 2>/dev/null || true; \
           cp -f "$IPERF_SRC/config.log" "$SRC/iperf-config.log" 2>/dev/null || true; \
           exit 1; }
    [ -f "$IPERF_SRC/src/iperf_config.h" ] \
      || { echo "configure did not produce src/iperf_config.h" >&2; exit 1; }
    echo "iperf_config.h generated"
  fi
fi

# Windows 腿源码兼容补丁：Windows 非阻塞 connect 失败回
# WSAEWOULDBLOCK（errno=EWOULDBLOCK），而 iperf 只判 errno ==
# EINPROGRESS，超时连接/重试路径会把"连接中"误判成失败。
# 只改三个引用点，unix 腿不动。
if [ "$PLATFORM" = "windows" ]; then
  for P in net.c iperf_tcp.c iperf_sctp.c; do
    sed -i -e 's/errno == EINPROGRESS/(errno == EINPROGRESS || errno == EWOULDBLOCK)/g' \
           -e 's/errno != EINPROGRESS/(errno != EINPROGRESS \&\& errno != EWOULDBLOCK)/g' \
      "$IPERF_SRC/src/$P" || true
  done
fi

# Windows compat patches (vs upstream 3.16): upstream never supported
# Windows; fixes are maintained in patches/windows/ and must be synced
# when the iperf version is upgraded.
#   iperf_util.c        readentropy: no /dev/urandom, srand+rand fallback
#   net.c               Nread/Nwrite: recv/send on sockets (POSIX read/write
#                       report EBADF on Windows sockets); close() mapped to
#                       closesocket (mingw never maps it; CRT close() on a
#                       socket descriptor can close an unrelated host fd)
#   iperf_udp.c         two write(s,..) call sites switched to send
#   iperf_client_api.c control-plane read switched to recv; close() mapped
#   iperf_api.c        iperf_new_stream: malloc buffer on Windows, no
#                       mkstemp+mmap (Linux-only sendfile path)
#   iperf_tcp.c        close() mapped to closesocket (Windows only ever
#                       closes SOCKETs here)
#   iperf_server_api.c close() mapped to closesocket (Windows only ever
#                       closes SOCKETs here)
# iperf_api.c / iperf_util.c keep the CRT close(): they close real file
# descriptors (stream buffers, log files), never sockets.
# Must run AFTER the EINPROGRESS sed above (patch files already carry
# that fix, so the overlay wins).
if [ "$PLATFORM" = "windows" ]; then
  for P in iperf_util.c net.c iperf_udp.c iperf_client_api.c iperf_api.c iperf_tcp.c iperf_server_api.c; do
    cp -f "$SRC/patches/windows/$P" "$IPERF_SRC/src/$P"
  done
  echo "windows compat patches applied"
fi

# ------------------------------------------------------------
# compile
# ------------------------------------------------------------
INCLUDES=""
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
  # FD_SETSIZE：JVM 进程的 socket 描述符动辄上千，默认 64 槽的
  # fd_set 会被 FD_SET 越界写坏；Windows 腿统一放大到 4096。
  SHARED_FLAG="-shared -O2 -std=gnu11 -D_WIN32_WINNT=0x0601 -DFD_SETSIZE=4096 -Wno-incompatible-pointer-types"
  SHARED_PREFIX=""
  SHARED_EXT="dll"
  EXTRA_LIBS="-lws2_32 -lwsock32 -Wl,-Bstatic -lwinpthread -Wl,-Bdynamic -lm"
  # mingw-w64 不提供 sys/socket.h（Windows 的 socket API 在 winsock2.h），
  # 用仓库自带的 shims/sys/socket.h 垫片（内容即 winsock2.h + ws2tcpip.h）
  INCLUDES="-I$SRC/shims"
else
  echo "unsupported platform: $PLATFORM" >&2
  exit 1
fi

SHARED_OUT="$TARGET_DIR/${SHARED_PREFIX}${NAME}.${SHARED_EXT}"
mkdir -p "$TARGET_DIR"

# Windows 腿缺失的 POSIX 实现（getline/kill），unix 腿不需要
if [ "$PLATFORM" = "windows" ]; then
  COMPAT_CS="$SRC/shims/chua_compat.c"
else
  COMPAT_CS=""
fi

# iperf 自带 t_*.c 是单元测试（每个都有自己的 main），与 libiperf
# 一起链接会 multiple definition of main，必须排除
IPERF_CS=$(ls "$IPERF_SRC/src"/*.c | grep -v '/t_[a-z]*\.c$' || true)
echo "compiler: $CC"
echo "iperf sources: $(echo "$IPERF_CS" | wc -l) files"

(
  cd "$SRC"
  $CC $ARCH_FLAG $SHARED_FLAG -O2 -std=gnu11 \
    -I"$IPERF_SRC/src" $INCLUDES \
    -o "$SHARED_OUT" \
    chuaiperf.c \
    $IPERF_CS \
    $COMPAT_CS \
    $EXTRA_LIBS
) 2>"$SRC/compile.log" || {
  echo "compile failed; see $SRC/compile.log" >&2
  grep -iE 'error:|undefined reference|cannot find|No such file' "$SRC/compile.log" | head -40 >&2 || true
  tail -30 "$SRC/compile.log" >&2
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