#ifndef CHUA_SHIM_SYS_RESOURCE_H
#define CHUA_SHIM_SYS_RESOURCE_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 sys/resource.h。iperf 对 getrusage /
 * struct rusage 的全部引用都包裹在 HAVE_GETRUSAGE / HAVE_SYS_RESOURCE_H
 * 里（模板保持 undef，Windows 走 GetProcessTimes 分支），垫片只需让
 * 无条件的 #include 成立，不引入任何符号。
 */
#endif