#ifndef CHUA_SHIM_POLL_H
#define CHUA_SHIM_POLL_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 poll.h 头文件（struct pollfd 与
 * WSAPoll 原型其实在 ws2tcpip.h 里）。net.c 无条件调用 poll()，
 * 这里只做函数映射，不重复定义结构体。
 */
#include <winsock2.h>
#include <ws2tcpip.h>

#ifndef _NFDS_T_DEFINED
#define _NFDS_T_DEFINED
typedef unsigned long nfds_t;
#endif

static int chua_poll(struct pollfd *fds, nfds_t nfds, int timeout) {
    return WSAPoll(fds, (ULONG) nfds, timeout);
}

#define poll(fds, nfds, timeout) chua_poll(fds, nfds, timeout)
#endif