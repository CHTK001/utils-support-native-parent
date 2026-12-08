#ifndef CHUA_SHIM_ARPA_INET_H
#define CHUA_SHIM_ARPA_INET_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 arpa/inet.h。inet_pton / inet_ntop
 * 等函数在 Windows 的 ws2tcpip.h 中，与 BSD 同名同义。
 */
#include <winsock2.h>
#include <ws2tcpip.h>
#endif