#ifndef CHUA_SHIM_SYS_RESOURCE_H
#define CHUA_SHIM_SYS_RESOURCE_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 sys/resource.h。iperf 3.16 的
 * cpu_util() 无条件使用 struct rusage + getrusage（RUSAGE_SELF）。
 * 用 GetProcessTimes 提供等价实现：内核/用户 CPU 时间。
 * daemon() 由 build.sh 在 iperf_config.h 里定义为 no-op stub，
 * 服务端守护进程化路径（fork/setsid）在 Windows 上不适用。
 */
#include <windows.h>
#include <sys/time.h>

struct rusage {
    struct timeval ru_utime;   /* user CPU time used */
    struct timeval ru_stime;   /* system CPU time used */
};

#define RUSAGE_SELF 0

static int chua_getrusage(int who, struct rusage *usage) {
    FILETIME creation, exit, kernel, user;
    ULARGE_INTEGER k, u;

    (void) who;
    if (!usage) {
        return 0;
    }
    if (!GetProcessTimes(GetCurrentProcess(), &creation, &exit, &kernel, &user)) {
        return -1;
    }
    k.LowPart = kernel.dwLowDateTime;
    k.HighPart = kernel.dwHighDateTime;
    u.LowPart = user.dwLowDateTime;
    u.HighPart = user.dwHighDateTime;

    usage->ru_stime.tv_sec = (long) (k.QuadPart / 10000000ULL);
    usage->ru_stime.tv_usec = (long) ((k.QuadPart % 10000000ULL) / 10);
    usage->ru_utime.tv_sec = (long) (u.QuadPart / 10000000ULL);
    usage->ru_utime.tv_usec = (long) ((u.QuadPart % 10000000ULL) / 10);
    return 0;
}

#define getrusage(who, usage) chua_getrusage(who, usage)
#endif