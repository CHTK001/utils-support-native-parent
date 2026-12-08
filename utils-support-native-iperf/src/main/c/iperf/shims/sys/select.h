#ifndef CHUA_SHIM_SYS_SELECT_H
#define CHUA_SHIM_SYS_SELECT_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 sys/select.h。struct fd_set 与
 * select() 在 Windows 的 winsock2.h 中，语义与 BSD select 一致。
 */
#include <winsock2.h>
#include <ws2tcpip.h>
#endif