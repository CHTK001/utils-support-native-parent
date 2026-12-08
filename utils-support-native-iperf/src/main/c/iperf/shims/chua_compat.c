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
