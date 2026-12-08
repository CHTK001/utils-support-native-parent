#ifndef CHUA_SHIM_NETINET_IN_H
#define CHUA_SHIM_NETINET_IN_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 netinet/in.h。iperf 多个源文件
 * 无条件 #include <netinet/in.h>，用 winsock2 的地址族定义垫片：
 * sockaddr_in / in_addr / IPPROTO_* 与 BSD 同名同义。
 */
#include <winsock2.h>
#include <ws2tcpip.h>
#endif