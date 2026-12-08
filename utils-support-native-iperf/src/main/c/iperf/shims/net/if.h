#ifndef CHUA_SHIM_NET_IF_H
#define CHUA_SHIM_NET_IF_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 net/if.h。iperf.h 无条件包含
 * 它只为取 IFNAMSIZ（接口名字最大长度）。Windows 没有该常量，
 * 按常见 16 字符定义；接口枚举在 iperf 里走 GetAdaptersAddresses
 * 的 _WIN32 分支，不消费此宏以外的内容。
 */
#ifndef IFNAMSIZ
#define IFNAMSIZ 16
#endif
#endif