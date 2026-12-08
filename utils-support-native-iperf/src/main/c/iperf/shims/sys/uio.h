#ifndef CHUA_SHIM_SYS_UIO_H
#define CHUA_SHIM_SYS_UIO_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 sys/uio.h。iperf_client_api.c 无条件
 * 包含它，但源码对 writev 的实际调用为 0（已全量核对），垫片只需成立。
 */
#endif