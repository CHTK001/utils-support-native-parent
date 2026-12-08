/*
 * chuaiperf —— libiperf 3.x 的程序化桥接层。
 *
 * 对外只暴露两个 C 符号：chua_iperf_version / chua_iperf_run。
 * 内部用 iperf 编程接口；注意 3.16 起 iperf_api.h 不再包含
 * iperf.h（后者才有 struct iperf_test 定义），两个头都要显式包含：
 *   iperf_new_test + iperf_defaults 构造 test，
 *   iperf_run_client 以客户端身份阻塞完成一次测量，
 *   结果从 test->bytes_sent / test->bytes_received 与
 *   test->result 的 interval_results 链表取抖动/丢包。
 *
 * 编译要求：iperf 3.16+（iperf_set_test_server_hostname 自该版本命名），
 * 构建脚本会先跑 configure 生成 iperf_config.h。
 */
#include <stdio.h>
#include <string.h>

#include "iperf.h"
#include <iperf_api.h>

#define CHUA_OUT_MAX 512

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
    return "chuaiperf 1.0.0 (iperf-api)";
}

/**
 * 发起一次客户端测速并阻塞到结束。
 */
CHUA_EXPORT int chua_iperf_run(const char *host, int port, int direction, int seconds,
                   char *out, int outLen) {
    if (host == NULL || out == NULL || outLen <= 0 || seconds < 1) {
        if (out != NULL && outLen > 5) {
            snprintf(out, outLen, "ERR=invalid arguments");
        }
        return -1;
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

    if (iperf_run_client(test) != 0) {
        /* 3.16 无 test->err 成员，用全局 i_errno + iperf_strerror */
        snprintf(out, outLen, "ERR=%s", iperf_strerror(i_errno));
        iperf_free_test(test);
        return -3;
    }

    /* 上行取发送字节数，下行取接收字节数 */
    uint64_t bytes = (test->reverse != 0) ? test->bytes_received : test->bytes_sent;
    double bits = (double)bytes * 8.0 / (double)seconds;

    /* 3.16 的抖动/丢包在 stream->result->interval_results 链表上：
     * test 本身没有 result，聚合所有 stream 最后一个 interval 的
     * jitter，丢包率 = cnt_error / (packet_count + cnt_error) */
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