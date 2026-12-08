#ifndef CHUA_SHIM_FCNTL_H
#define CHUA_SHIM_FCNTL_H
/*
 * mingw-w64 的 fcntl.h 没有 F_GETFL / F_SETFL / O_NONBLOCK（Windows
 * 的非阻塞语义在 ioctlsocket(FIONBIO)）。net.c 的超时连接与非阻塞
 * 设置无条件调用 fcntl，这里做等价映射：
 *   - F_GETFL：ioctlsocket 读当前非阻塞位（0/1）
 *   - F_SETFL：把整个 flags 当 FIONBIO mode（仅最低位有意义，
 *     iperf 只按 O_NONBLOCK 位翻转）
 */
#include <winsock2.h>
#include <sys/types.h>
#include <stdarg.h>

/* mingw 的 open() 支持这些标志；垫片自身遮蔽了系统 fcntl.h，
 * O_* 常量必须自带（iperf_api.c 打开输出文件用 O_RDONLY/O_WRONLY/O_CREAT/O_TRUNC）。*/
#ifndef O_RDONLY
#define O_RDONLY 0x0000
#endif
#ifndef O_WRONLY
#define O_WRONLY 0x0001
#endif
#ifndef O_RDWR
#define O_RDWR   0x0002
#endif
#ifndef O_CREAT
#define O_CREAT  0x0100
#endif
#ifndef O_TRUNC
#define O_TRUNC  0x0200
#endif
#ifndef O_APPEND
#define O_APPEND 0x0800
#endif

#ifndef F_GETFL
#define F_GETFL 3
#endif
#ifndef F_SETFL
#define F_SETFL 4
#endif
#ifndef O_NONBLOCK
#define O_NONBLOCK 0x4000
#endif

static int chua_fcntl(int fd, int cmd, ...) {
    va_list ap;
    int arg;

    va_start(ap, cmd);
    arg = va_arg(ap, int);
    va_end(ap);

    if (cmd == F_GETFL) {
        u_long mode = 0;
        if (ioctlsocket((SOCKET) fd, FIONBIO, &mode) == SOCKET_ERROR) {
            return -1;
        }
        return (int) mode;
    }
    if (cmd == F_SETFL) {
        u_long mode = (u_long) arg;
        if (ioctlsocket((SOCKET) fd, FIONBIO, &mode) == SOCKET_ERROR) {
            return -1;
        }
        return 0;
    }
    return -1;
}

#define fcntl(fd, cmd, ...) chua_fcntl(fd, cmd, __VA_ARGS__)
#endif