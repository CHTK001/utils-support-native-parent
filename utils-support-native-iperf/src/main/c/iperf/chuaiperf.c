/*
 * chuaiperf —— libiperf 3.x 的程序化桥接层。
 *
 * 对外只暴露两个 C 符号：chua_iperf_version / chua_iperf_run。
 * 内部用 iperf_api.h 的编程接口：
 *   iperf_new_test + iperf_defaults 构造 test，
 *   iperf_run_client 以客户端身份阻塞完成一次测量，
 *   结果从 test->bytes_sent / test->bytes_received 与
 *   test->result 的抖动/丢包统计取得。
 *
 * 编译要求：iperf 3.9+（iperf_set_test_server_host 自 3.9 加入），
 * 推荐 3.16 头文件；链接方式取决于构建脚本（默认静态链接 iperf 源）。
 */
#include <stdio.h>
#include <string.h>

#include <iperf_api.h>

#define CHUA_OUT_MAX 512

/**
 * 桥接版本
 */
const char *chua_iperf_version(void) {
    return "chuaiperf 1.0.0 (iperf-api)";
}

/**
 * 发起一次客户端测速并阻塞到结束。
 */
int chua_iperf_run(const char *host, int port, int direction, int seconds,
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
    iperf_set_test_server_host(test, host);
    iperf_set_test_server_port(test, port);
    iperf_set_test_duration(test, seconds);

    if (iperf_run_client(test) != 0) {
        const char *err = (test->err != NULL) ? test->err : "iperf client failed";
        snprintf(out, outLen, "ERR=%s", err);
        iperf_free_test(test);
        return -3;
    }

    /* 上行取发送字节数，下行取接收字节数 */
    uint64_t bytes = (test->reverse != 0) ? test->bytes_received : test->bytes_sent;
    double bits = (double)bytes * 8.0 / (double)seconds;

    double jitter = 0.0;
    double loss = 0.0;
    if (test->result != NULL) {
        jitter = (double)test->result->jitter;
        if (test->result->packets_transferred > 0) {
            loss = 100.0 * (double)test->result->packets_lost
                    / (double)test->result->packets_transferred;
        }
    }

    snprintf(out, outLen, "bits=%.0f jit=%.3f loss=%.2f", bits, jitter, loss);
    iperf_free_test(test);
    return 0;
}