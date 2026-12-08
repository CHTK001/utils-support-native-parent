#ifndef CHUA_SHIM_NETINET_TCP_H
#define CHUA_SHIM_NETINET_TCP_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 netinet/tcp.h。iperf.h 无条件
 * #include <netinet/tcp.h>，用 winsock2 的 TCP_* 选项常量垫片
 * （TCP_NODELAY 等在 ws2tcpip.h 中）。
 */
#include <winsock2.h>
#include <ws2tcpip.h>
#endif