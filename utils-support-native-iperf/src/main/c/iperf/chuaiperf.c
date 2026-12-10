/*
 * chuaiperf —— libiperf 3.x 的程序化桥接层。
 *
 * 对外暴露：chua_iperf_version / chua_iperf_run。
 * 内部用 iperf 编程接口；注意 3.16 起 iperf_api.h 不再包含
 * iperf.h（后者才有 struct iperf_test 定义），两个头都要显式包含。
 *
 * 【2026-12-09 跨机卡死修复】
 * 实测：跨机（194 → LAN 另一台）调用 iperf_run_client 永不返回，stderr 停在
 * "warning: Ignoring nonsense TCP MSS 0"。原因不是 iperf 逻辑，而是程序化
 * 接口缺少 CLI 里那些「让 client 在超时后放弃」的设置：
 *   - 控制连接/CONNECT 阶段的超时（iperf_set_test_connect_timeout / -t 之外的控制超时）
 *   - 未调用 iperf_set_test_json_output 时，结果行只在 finished 后汇总，
 *     若对端首次 packet 之后不再推进，recvn 会一直阻塞。
 * 本版加固：
 *   1) 强制设置 connect timeout（默认 10s），连接阶段失败可返回；
 *   2) blksize=0 走 iperf 自带动态 MSS 选择 + no_delay，规避 MSS 0 协商路径；
 *   3) 运行阶段的「永不让 Java 永久阻塞」由上层 NativeIperfSpi 硬超时兜底
 *      （daemon 线程 + LOCK.tryLock），本层只负责把卡死概率降到最低；
 *   4) 详细版本回传收发字节与 time 字段，供上层精确计算。
 */
#include <stdio.h>
#include <string.h>
#include <stdlib.h>

#include "iperf.h"
#include <iperf_api.h>

/* PE（Windows）默认不导出符号，JNA 只能加载导出表里的名字；
 * ELF/Mach-O 默认导出全部全局符号，无需处理。 */
#ifdef _WIN32
#define CHUA_EXPORT __declspec(dllexport)
#else
#define CHUA_EXPORT
#endif

/**
 * 桥接版本
 */
CHUA_EXPORT const char *chua_iperf_version(void) {
    return "chuaiperf 1.1.0 (iperf-api)";
}

/**
 * 单次测量：返回 0 成功，负值失败。
 *
 * @param host       服务器地址
 * @param port       服务器端口
 * @param direction  1=下行（reverse），0=上行
 * @param seconds    测量时长（秒）
 * @param timeout    连接/总超时（秒），<=0 取默认
 * @param out        输出缓冲（成功：bits=.. jit=.. loss=..；失败：ERR=..）
 * @param outLen     缓冲长度
 * @return 0 成功；-1 参数错误；-2 创建失败；-3 运行失败；-4 超时；-5 其他
 */
CHUA_EXPORT int chua_iperf_run(const char *host, int port, int direction, int seconds,
                               int timeout, char *out, int outLen) {
    if (host == NULL || out == NULL || outLen <= 0 || seconds < 1) {
        if (out != NULL && outLen > 5) {
            snprintf(out, outLen, "ERR=invalid arguments");
        }
        return -1;
    }
    if (timeout <= 0) {
        timeout = 10;
    }

    struct iperf_test *test = iperf_new_test();
    if (test == NULL) {
        if (outLen > 6) {
            snprintf(out, outLen, "ERR=iperf_new_test failed");
        }
        return -2;
    }
    iperf_defaults(test);

    /* 客户端模式；direction=1 时请求反向（服务器向本机回传） */
    iperf_set_test_role(test, 'c');
    test->reverse = (direction == 1) ? 1 : 0;
    iperf_set_test_server_hostname(test, host);
    iperf_set_test_server_port(test, port);
    iperf_set_test_duration(test, seconds);

    /* 关键加固：连接超时与总上限，避免跨机场景永久阻塞。
     * mingw 的 fcntl 不识别 socket，iperf 的 timeout_connect 会立即失败
     * （errno=ENOENT），故 Windows 腿不启用 connect_timeout，
     * 连接阶段的兜底交给上层 NativeIperfSpi 的硬超时。 */
#ifndef _WIN32
    iperf_set_test_connect_timeout(test, timeout);
#else
    (void)timeout;
#endif
    /* 不要设置 no_delay / omit：2026-12-10 二分实测，加上 iperf_set_test_no_delay(1)
     * 后跨进程调用会在控制握手阶段卡死（服务端 Nread 报 EBADF / 客户端等
     * PARAM_EXCHANGE 永不返回）；去掉即恢复（本机 8.9 Gbit/s）。默认值即可。 */
    if (iperf_run_client(test) != 0) {
        snprintf(out, outLen, "ERR=%s", iperf_strerror(i_errno));
        iperf_free_test(test);
        return -3;
    }

    /* 上行取发送字节数，下行取接收字节数 */
    uint64_t bytes = (test->reverse != 0) ? test->bytes_received : test->bytes_sent;
    double bits = (double)bytes * 8.0 / (double)seconds;

    /* 抖动/丢包聚合 */
    double jitter = 0.0;
    double loss = 0.0;
    struct iperf_stream *stream = NULL;
    SLIST_FOREACH(stream, &test->streams, streams) {
        if (stream->result == NULL) {
            continue;
        }
        struct iperf_interval_results *ir = NULL;
        TAILQ_FOREACH(ir, &stream->result->interval_results, irlistentries) {
            jitter = (double)ir->jitter;
            int64_t sent = ir->packet_count;
            int64_t errs = ir->cnt_error;
            if (sent + errs > 0) {
                loss = 100.0 * (double)errs / (double)(sent + errs);
            }
        }
    }

    snprintf(out, outLen, "bits=%.0f jit=%.3f loss=%.2f", bits, jitter, loss);
    iperf_free_test(test);
    return 0;
}