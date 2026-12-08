#ifndef CHUA_SHIM_NETDB_H
#define CHUA_SHIM_NETDB_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 netdb.h。getaddrinfo /
 * getnameinfo / struct addrinfo 在 Windows 的 ws2tcpip.h 中，
 * struct hostent 在 winsock2.h 中，同名同义。
 */
#include <winsock2.h>
#include <ws2tcpip.h>
#endif