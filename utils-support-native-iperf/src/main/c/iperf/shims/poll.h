#ifndef CHUA_SHIM_POLL_H
#define CHUA_SHIM_POLL_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 poll.h。net.c 无条件使用 poll()。
 * Windows 内建 WSAPoll，语义与 POSIX poll 一致（fd 集合 + 超时，
 * revents 回报），直接映射。注意 Windows 的 fd 是 SOCKET handles，
 * 传文件描述符会失败——iperf net.c 只对 socket 轮询，符合语义。
 */
#include <winsock2.h>
#include <ws2tcpip.h>

typedef int nfds_t;

struct pollfd {
    int fd;
    short events;
    short revents;
};

#define POLLIN 0x0001
#define POLLOUT 0x0004
#define POLLERR 0x0008
#define POLLHUP 0x0010
#define POLLNVAL 0x0020

static int chua_poll(struct pollfd *fds, nfds_t nfds, int timeout) {
    return WSAPoll(fds, (ULONG) nfds, timeout);
}

#define poll(fds, nfds, timeout) chua_poll(fds, nfds, timeout)
#endif