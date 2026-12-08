/*
 * chua_compat.c — Windows 腿（mingw 交叉编译）缺失的 POSIX 函数实现。
 * 仅在 _WIN32 下编译有效，unix 腿不编译本文件。
 *
 *  - getline：iperf_auth.c:422 密码提示路径使用（stdio 行读取）。
 *  - kill：iperf_api.c:4713 用 kill(pid, 0) 做 PID 存活探测。
 *    Windows 语义：OpenProcess 成功即存活；sig != 0 时 TerminateProcess。
 */
#ifdef _WIN32

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/types.h>
#include <errno.h>
#include <windows.h>

/* WSAStartup：iperf 3.16 上游在 Windows 从不调用它，而 getaddrinfo 在
 * 未初始化 Winsock 的进程里直接回 WSASYSNOTREADY(10093)——独立编译的
 * iperf3.exe server 因此永远 bind 失败（DLL 形态没事，因为 JVM 宿主
 * 启动时已初始化 Winsock）。进程级构造器在 exe 启动与 DLL 载入时各
 * 跑一次；WSAStartup 本身按引用计数幂等，重复调用无害。 */
__attribute__((constructor)) static void chua_winsock_init(void) {
    WSADATA wsa;
    WSAStartup(MAKEWORD(2, 2), &wsa);
}

ssize_t chua_getline(char **lineptr, size_t *n, FILE *stream) {
    size_t pos = 0;
    int c;

    if (lineptr == NULL || n == NULL || stream == NULL) {
        errno = EINVAL;
        return -1;
    }
    if (*lineptr == NULL || *n == 0) {
        *n = 128;
        *lineptr = (char *) malloc(*n);
        if (*lineptr == NULL) {
            errno = ENOMEM;
            return -1;
        }
    }
    while ((c = fgetc(stream)) != EOF) {
        if (pos + 1 >= *n) {
            size_t newn = *n * 2;
            char *np = (char *) realloc(*lineptr, newn);
            if (np == NULL) {
                errno = ENOMEM;
                return -1;
            }
            *lineptr = np;
            *n = newn;
        }
        (*lineptr)[pos++] = (char) c;
        if (c == '\n') {
            break;
        }
    }
    if (pos == 0) {
        /* EOF 或读错误：POSIX 口径返回 -1 */
        return -1;
    }
    (*lineptr)[pos] = '\0';
    return (ssize_t) pos;
}

int chua_kill(pid_t pid, int sig) {
    if (pid <= 0) {
        errno = EINVAL;
        return -1;
    }
    if (sig == 0) {
        /* 存活探测：能打开进程句柄即存在 */
        HANDLE h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, (DWORD) pid);
        if (h == NULL) {
            errno = ESRCH;
            return -1;
        }
        CloseHandle(h);
        return 0;
    }
    {
        HANDLE h = OpenProcess(PROCESS_TERMINATE, FALSE, (DWORD) pid);
        if (h == NULL) {
            errno = ESRCH;
            return -1;
        }
        if (TerminateProcess(h, 1) == 0) {
            CloseHandle(h);
            errno = EPERM;
            return -1;
        }
        CloseHandle(h);
        return 0;
    }
}

#endif /* _WIN32 */
