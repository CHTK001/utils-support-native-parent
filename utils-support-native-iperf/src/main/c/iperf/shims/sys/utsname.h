#ifndef CHUA_SHIM_SYS_UTSNAME_H
#define CHUA_SHIM_SYS_UTSNAME_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 sys/utsname.h。iperf_util.c 的
 * get_system_info() 无条件调用 uname()。Windows 没有 POSIX uname，
 * 提供最小实现（只填 machine 字段），该函数仅用于展示信息。
 */
#include <string.h>

struct utsname {
    char sysname[65];
    char nodename[65];
    char release[65];
    char version[65];
    char machine[65];
};

static int chua_uname(struct utsname *u) {
    if (!u) {
        return -1;
    }
    u->sysname[0] = '\0';
    u->nodename[0] = '\0';
    u->release[0] = '\0';
    u->version[0] = '\0';
#if defined(_M_X64) || defined(__x86_64__) || defined(_WIN64)
    strcpy(u->machine, "x86_64");
#else
    strcpy(u->machine, "unknown");
#endif
    return 0;
}

#define uname chua_uname
#endif