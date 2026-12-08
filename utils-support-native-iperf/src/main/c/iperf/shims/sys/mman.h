#ifndef CHUA_SHIM_SYS_MMAN_H
#define CHUA_SHIM_SYS_MMAN_H
/*
 * mingw-w64（Ubuntu apt 包）不提供 sys/mman.h。iperf 对 mmap 的
 * 引用都包裹在 HAVE_MMAP 里（模板保持 undef），垫片只需让无条件的
 * #include 成立，不引入任何符号。
 */
#endif