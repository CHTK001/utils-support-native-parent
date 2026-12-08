#ifndef CHUA_SHIM_SYS_SOCKET_H
#define CHUA_SHIM_SYS_SOCKET_H
/*
 * mingw-w64 不提供 sys/socket.h（Windows 的 socket API 在 winsock2.h）。
 * iperf 源码无条件 #include <sys/socket.h>，这里用 winsock2 垫片：
 * winsock 与 BSD socket 同名同义，编译期符号一致，链接 ws2_32 即可。
 * 必须先于 windows.h 引入——本垫片内部已保证顺序。
 */
#include <winsock2.h>
#include <ws2tcpip.h>
#endif