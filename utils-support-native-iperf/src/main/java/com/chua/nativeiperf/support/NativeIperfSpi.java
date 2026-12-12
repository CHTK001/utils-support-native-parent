package com.chua.nativeiperf.support;

import com.chua.common.support.nativeapi.SpeedTestDirection;
import com.chua.common.support.nativeapi.SpeedTestMode;
import com.chua.common.support.nativeapi.SpeedTestProvider;
import com.chua.common.support.nativeapi.SpeedTestReport;
import com.chua.common.support.nativeapi.SpeedTestRequest;
import com.chua.common.support.nativeapi.SpeedTestResult;
import com.chua.common.support.nativeapi.SpeedTestStatus;
import com.chua.common.support.nativeapi.SpeedTestSummary;
import com.chua.common.support.nativeapi.SpeedTestTarget;
import com.chua.common.support.spi.annotations.Spi;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * {@link SpeedTestProvider} 的 native 实现。
 *
 * <p>JNA 类型收敛在本模块内：契约层只见记录与枚举。每个目标经
 * {@link IperfBridge#run} 同步阻塞测量，多目标按 {@link SpeedTestRequest#parallelism()}
 * 并发调度；native 调用内部串行取锁，避免 iperf 内部全局状态竞争。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Spi("native")
public final class NativeIperfSpi implements SpeedTestProvider {

    /**
     * C 侧回传统计量行：{@code bits=1234567 jit=0.500 loss=0.00}
     */
    private static final Pattern METRIC_LINE =
            Pattern.compile("bits=(\\d+) jit=([0-9.eE+-]+) loss=([0-9.eE+-]+)");

    /**
     * 错误行前缀
     */
    private static final String ERROR_PREFIX = "ERR=";

    /**
     * 默认单次测速时长（秒），请求缺省时兜底
     */
    private static final int DEFAULT_SECONDS = 10;

    /**
     * 超时宽限（秒）：native 测量的硬上限 = 时长 + 该宽限。
     *
     * <p>native 桥在跨机异常（如 MSS 协商失败）时可能永不返回，若不加超时，
     * 一次卡死会连同 {@code synchronized (IperfBridge.class)} 永久毒化后续所有请求。</p>
     */
    private static final int TIMEOUT_GRACE_SECONDS = 20;

    @Override
    public boolean available() {
        return IperfBridge.available();
    }

    @Override
    public String version() {
        try {
            return IperfBridge.version();
        } catch (Throwable e) {
            return null;
        }
    }

    @Override
    public SpeedTestReport measure(SpeedTestRequest request) {
        if (!available() || request == null || request.targets().isEmpty()) {
            return new SpeedTestReport(List.of(), SpeedTestSummary.empty());
        }
        List<SpeedTestTarget> targets = request.targets();
        int seconds = (int) Math.max(1, request.duration().toSeconds());
        int workers = Math.min(Math.max(1, request.parallelism()), Math.max(1, targets.size()));
        long budgetMillis = (seconds + TIMEOUT_GRACE_SECONDS) * 1000L;
        ExecutorService pool = new java.util.concurrent.ThreadPoolExecutor(
                workers, workers, 0L, java.util.concurrent.TimeUnit.MILLISECONDS,
                new java.util.concurrent.LinkedBlockingQueue<>(), r -> {
            Thread t = new Thread(r, "iperf-speedtest");
            t.setDaemon(true);
            return t;
        });
        try {
            List<Future<SpeedTestResult>> futures = new ArrayList<>(targets.size());
            for (SpeedTestTarget target : targets) {
                futures.add(pool.submit(() -> runOne(target, request.direction(), seconds)));
            }
            List<SpeedTestResult> results = new ArrayList<>(targets.size());
            for (int i = 0; i < futures.size(); i++) {
                SpeedTestTarget target = targets.get(i);
                try {
                    // 硬超时：native 调用卡死时不再永久等待，直接判失败并继续后续目标
                    results.add(futures.get(i).get(budgetMillis, TimeUnit.MILLISECONDS));
                } catch (TimeoutException e) {
                    futures.get(i).cancel(true);
                    results.add(SpeedTestResult.failed(target.ip(), target.port(), target.label(),
                            target.category(),
                            "测速超时（>" + (seconds + TIMEOUT_GRACE_SECONDS) + "s 未返回）"));
                } catch (ExecutionException | InterruptedException e) {
                    if (e instanceof InterruptedException) {
                        Thread.currentThread().interrupt();
                    }
                    results.add(SpeedTestResult.failed(target.ip(), target.port(), target.label(),
                            target.category(), "测速调度失败: " + shortMessage(e)));
                }
            }
            SpeedTestSummary summary = SpeedTestSummary.of(results);
            if (request.mode() == SpeedTestMode.TOTAL) {
                return new SpeedTestReport(List.of(), summary);
            }
            return new SpeedTestReport(results, SpeedTestSummary.empty());
        } finally {
            pool.shutdownNow();
        }
    }

    /**
     * 提取可读的失败原因（避免把整条堆栈塞进报告）。
     *
     * @param e 异常
     * @return 简短描述
     */
    private static String shortMessage(Throwable e) {
        Throwable cause = e.getCause() != null ? e.getCause() : e;
        String msg = cause.getMessage();
        return msg == null || msg.isBlank() ? cause.getClass().getSimpleName() : msg;
    }

    /**
     * 对单个目标执行一次 iperf 测量。
     *
     * @param target   目标
     * @param direction 方向
     * @param seconds  持续秒数
     * @return 测量结果
     */
    private SpeedTestResult runOne(SpeedTestTarget target, SpeedTestDirection direction, int seconds) {
        byte[] out = new byte[IperfBridge.OUTPUT_BUFFER_SIZE];
        // iperf 内部有全局状态，native 调用必须串行；但不能用 synchronized 无限等待——
        // 若上一个调用卡死，这里会在超时后直接判失败，而不是把线程永久挂住。
        boolean locked = false;
        try {
            locked = IperfBridge.LOCK.tryLock(seconds + TIMEOUT_GRACE_SECONDS, TimeUnit.SECONDS);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        if (!locked) {
            return SpeedTestResult.failed(target.ip(), target.port(), target.label(),
                    target.category(), "测速忙碌或上一个测量未结束，请稍后重试");
        }
        try {
            int rc;
            try {
                rc = IperfBridge.run(target.ip(), target.port(),
                        direction == SpeedTestDirection.UP ? 0 : 1, seconds, out);
            } catch (Throwable e) {
                return SpeedTestResult.failed(target.ip(), target.port(), target.label(),
                        target.category(), "iperf 桥调用异常: " + e.getMessage());
            }
            if (rc != 0) {
                return SpeedTestResult.failed(target.ip(), target.port(), target.label(),
                        target.category(), parseError(out));
            }
            Matcher matcher = METRIC_LINE.matcher(parseText(out));
            if (!matcher.matches()) {
                return SpeedTestResult.failed(target.ip(), target.port(), target.label(),
                        target.category(), parseError(out));
            }
            long bits = Long.parseLong(matcher.group(1));
            double jitter = Double.parseDouble(matcher.group(2));
            double loss = Double.parseDouble(matcher.group(3));
            return new SpeedTestResult(target.ip(), target.port(), target.label(), target.category(),
                    bits, jitter, loss, SpeedTestStatus.SUCCESS, null);
        } finally {
            IperfBridge.LOCK.unlock();
        }
    }

    /**
     * 解析输出缓冲为零结尾的 UTF-8 文本
     *
     * @param out 输出缓冲
     * @return 文本
     */
    private static String parseText(byte[] out) {
        int len = 0;
        while (len < out.length && out[len] != 0) {
            len++;
        }
        return new String(out, 0, len, StandardCharsets.UTF_8);
    }

    /**
     * 解析错误原因
     *
     * @param out 输出缓冲
     * @return 错误文本
     */
    private static String parseError(byte[] out) {
        String text = parseText(out);
        int idx = text.indexOf(ERROR_PREFIX);
        if (idx >= 0) {
            return text.substring(idx + ERROR_PREFIX.length());
        }
        return text.isEmpty() ? "iperf 未知失败" : text;
    }
}