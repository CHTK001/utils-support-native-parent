package com.chua.nativeiperf.support;

import com.chua.common.support.nativeapi.SpeedTestDirection;
import com.chua.common.support.nativeapi.SpeedTestMode;
import com.chua.common.support.nativeapi.SpeedTestProvider;
import com.chua.common.support.nativeapi.SpeedTestReport;
import com.chua.common.support.nativeapi.SpeedTestRequest;
import com.chua.common.support.nativeapi.SpeedTestSummary;
import com.chua.common.support.nativeapi.SpeedTestTarget;
import org.junit.jupiter.api.DisplayName;
import org.junit.jupiter.api.Test;

import java.time.Duration;
import java.util.List;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

/**
 * 测速原生能力门户测试。
 *
 * <p>被测面是调用方（monitor 业务层）真正依赖的门户类型 {@link SpeedTestProvider}，
 * 而不是内部桥 {@code IperfBridge} 或私有解析方法。覆盖两条业务结论：</p>
 * <ul>
 *   <li>原生库不可用时，{@code measure} 必须返回空报告——<b>绝不伪造吞吐</b>；</li>
 *   <li>版本契约：能力可用时版本必须可辨识（含 chuaiperf），不可用时为 null，
 *       让上层据此把 {@code supported} 判为 false。</li>
 * </ul>
 *
 * <p>本测试不发起真实测速（需要可达的 iperf3 对端），因此不会因网络环境失败。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
class SpeedTestProviderTest {

    /**
     * 经门户接口取实现（调用方的实际用法）。
     */
    private SpeedTestProvider provider() {
        return new NativeIperfSpi();
    }

    @Test
    @DisplayName("门户契约：null 请求返回空报告，summary 为空统计（不抛异常、不给假数据）")
    void measureNullYieldsEmptyReport() {
        SpeedTestReport report = provider().measure(null);
        assertNotNull(report, "空请求应返回空报告");
        assertTrue(report.results() == null || report.results().isEmpty(), "不得产出任何结果行");
        SpeedTestSummary summary = report.summary();
        assertNotNull(summary, "汇总对象不应为 null");
        assertEquals(0, summary.total(), "空请求的总数必须为 0");
        assertEquals(0, summary.success(), "空请求不得虚报成功");
    }

    @Test
    @DisplayName("版本契约：能力不可用时为 null；可用时必须含 chuaiperf（供上层判定 supported）")
    void versionContractMatchesAvailability() {
        SpeedTestProvider provider = provider();
        String version = provider.version();
        if (provider.available()) {
            assertNotNull(version, "可用时版本不能为 null");
            assertTrue(version.toLowerCase().contains("chuaiperf"),
                    "可用时版本应可辨识，实际: " + version);
        } else {
            assertEquals(null, version, "不可用时版本必须为 null，让 supported 回落 false");
        }
    }

    @Test
    @DisplayName("原生库缺失时 measure 不伪造数据：即使给了目标也返回空结果")
    void unavailableProviderNeverFakesThroughput() {
        SpeedTestProvider provider = provider();
        if (provider.available()) {
            // 环境里有原生库时，本用例不联网，跳过「缺失」分支的断言（不制造外部依赖）
            return;
        }
        List<SpeedTestTarget> targets = List.of(new SpeedTestTarget(
                "192.0.2.1", 5201, "TEST · Unreachable",
                "LAN", SpeedTestTarget.TargetType.LAN));
        SpeedTestReport report = provider.measure(new SpeedTestRequest(
                targets, Duration.ofSeconds(1), SpeedTestDirection.DOWN, SpeedTestMode.PER_IP, 1));

        assertNotNull(report);
        assertTrue(report.results() == null || report.results().isEmpty(),
                "原生库缺失时不得产出结果行");
        assertEquals(0, report.summary().success(), "绝不允许以 0 吞吐冒充「成功」");
    }

    @Test
    @DisplayName("门户能力位与实现一致：available() 不抛异常且可重复调用（供 capability 探测）")
    void availableIsStable() {
        SpeedTestProvider provider = provider();
        boolean first = provider.available();
        boolean second = provider.available();
        assertEquals(first, second, "两次探测结果必须一致，避免 capability 抖动");
        assertFalse(first && provider.version() == null, "可用时版本不应为 null");
    }
}
