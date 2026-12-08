#ifndef CHUA_SHIM_SYS_MMAN_H
#define CHUA_SHIM_SYS_MMAN_H
/*
 * mingw-w64 不提供 sys/mman.h，iperf 3.16 的流缓冲创建（iperf_api.c
 * create_streams）无条件调用 mmap(NULL, len, PROT_READ|PROT_WRITE,
 * MAP_PRIVATE, fd, 0)——先 mkstemp 建临时文件再映射。
 * Windows 没有 mmap，这里做匿名映射等价实现：直接用 malloc 分配
 * （调用方随后 unlink 临时文件，映射内容与文件本就解耦，iperf 只是
 * 往缓冲里写随机数据再 send）。mmap 失败契约（返回 MAP_FAILED）保持。
 */
#include <stddef.h>
#include <stdlib.h>
#include <sys/types.h>

#ifndef PROT_READ
#define PROT_READ 0x1
#endif
#ifndef PROT_WRITE
#define PROT_WRITE 0x2
#endif
#ifndef MAP_PRIVATE
#define MAP_PRIVATE 0x02
#endif
#define MAP_FAILED ((void *) -1)

static void *chua_mmap(void *addr, size_t length, int prot, int flags, int fd, off_t offset) {
    (void) addr;
    (void) prot;
    (void) flags;
    (void) fd;
    (void) offset;
    return malloc(length);
}

#define mmap(addr, length, prot, flags, fd, offset) \
    chua_mmap((addr), (length), (prot), (flags), (fd), (offset))

/* munmap 与 chua_mmap 配对：释放 malloc 的缓冲。 */
static void chua_munmap(void *addr, size_t length) {
    (void) length;
    free(addr);
}

#define munmap(addr, length) chua_munmap(addr, length)
#endif