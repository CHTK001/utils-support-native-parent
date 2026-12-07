#ifndef CHUA_IPERF_H
#define CHUA_IPERF_H

#ifdef __cplusplus
extern "C" {
#endif

/**
 * 桥接版本（"chuaiperf 1.0.0 (iperf-api)"）
 */
const char *chua_iperf_version(void);

/**
 * 发起一次 iperf 客户端测速并阻塞到结束。
 *
 * @param host      服务器地址
 * @param port      服务器端口
 * @param direction 0 上行（客户端发送），1 下行（反向接收，服务器回传）
 * @param seconds   持续秒数（>=1）
 * @param out       输出缓冲，建议至少 512 字节
 * @param outLen    输出缓冲长度
 * @return 0 成功（out 为 "bits=<bit/s> jit=<ms> loss=<%>"），
 *         <0 失败（out 为 "ERR=<原因>"）
 */
int chua_iperf_run(const char *host, int port, int direction, int seconds,
                   char *out, int outLen);

#ifdef __cplusplus
}
#endif

#endif /* CHUA_IPERF_H */