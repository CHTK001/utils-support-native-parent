package com.chua.nmap.support;

import com.chua.common.support.nativeapi.NmapScanner;
import com.chua.common.support.nativeapi.PortProtocol;
import com.chua.nmap.support.bridge.RustNmapBridge;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

import java.net.ServerSocket;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.junit.jupiter.api.Assumptions.assumeTrue;

/**
 * 本模块门户测试：{@link RustNmapScanner}（{@link NmapScanner} 在本模块的唯一实现）。
 *
 * <p>断言落在调用方真正读到的业务结论：真实回环扫描的端口必须带传输层协议与
 * 按端口推断的应用层协议；服务识别必须把 Rust 侧小写协议名对齐成 {@link PortProtocol}。
 * 原生库缺失或平台产物缺导出时按 {@code @Test} 计数跳过的口径显式跳过，不伪造通过。</p>
 */
class RustNmapScannerPortalTest {

    private static final String HOST = "127.0.0.1";

    private static final NmapScanner SCANNER = new RustNmapScanner();

    /** 非空表示本环境无法跑原生链路，用例逐个 skip 并保留原因。 */
    private static String skipReason;

    /** 原生库是否导出 detectService（Linux 旧 .so 缺该导出）。 */
    private static boolean detectServiceUsable = true;

    /** detectService 不可用的原因。 */
    private static String detectServiceSkipReason;

    @BeforeAll
    static void probeNative() {
        if (!RustNmapBridge.isLoaded()) {
            skipReason = "原生库未加载: " + RustNmapBridge.getLoadError();
            return;
        }
        try {
            RustNmapBridge.detectService(HOST, 445, 2000);
        } catch (UnsatisfiedLinkError e) {
            detectServiceUsable = false;
            detectServiceSkipReason = "本平台产物缺 detectService 导出: " + e.getMessage();
        } catch (RuntimeException e) {
            // 探测目标不可达属正常业务返回，不影响可用性判定
            detectServiceUsable = true;
        }
    }

    @BeforeEach
    void requireNative() {
        assumeTrue(skipReason == null, skipReason);
    }

    @Test
    void realScanReportsOpenPortWithTcpAndInferredProtocol() throws Exception {
        try (ServerSocket server = new ServerSocket(0)) {
            int port = server.getLocalPort();
            NmapScanner.ScanResult result = SCANNER.scanTcpPorts(HOST, new int[]{port});

            assertEquals(1, result.getOpenPorts(), "真实监听端口必须被扫为开放");
            assertEquals(1, result.getPorts().size(), "扫描结果条数应与开放端口数一致");
            NmapScanner.PortInfo info = result.getPorts().get(0);
            assertEquals(port, info.getPort());
            assertEquals("TCP", info.getProtocol(), "传输层协议必须是 TCP");
            assertEquals(NmapScanner.PortState.OPEN, info.getState());
            // 动态端口不在 21..8443 惯例表内，只能推断为 UNKNOWN，不得猜成别的协议
            assertEquals(PortProtocol.UNKNOWN, info.getServiceProtocol(), "表外端口必须推断为 UNKNOWN");
        }
    }

    @Test
    void closedPortIsNotCountedAsOpen() throws Exception {
        int port;
        try (ServerSocket server = new ServerSocket(0)) {
            port = server.getLocalPort();
        }
        NmapScanner.ScanResult result = SCANNER.scanTcpPorts(HOST, new int[]{port});
        // 该实现逐个端口返回记录（含 CLOSED），但开放计数必须是 0，且状态不得写成 OPEN
        assertEquals(0, result.getOpenPorts(), "已释放端口不得被记为开放");
        assertEquals(1, result.getPorts().size(), "逐端口扫描应返回该端口一条记录");
        NmapScanner.PortInfo info = result.getPorts().get(0);
        assertEquals(port, info.getPort());
        assertEquals(NmapScanner.PortState.CLOSED, info.getState(), "已释放端口状态必须是 CLOSED");
    }

    @Test
    void detectServiceAlignsRustProtocolNameWithPortProtocol() {
        assumeTrue(detectServiceUsable, detectServiceSkipReason);
        assertProtocol(445, PortProtocol.SMB);
        assertProtocol(443, PortProtocol.HTTPS);
        assertProtocol(3306, PortProtocol.MYSQL);
        assertProtocol(6379, PortProtocol.REDIS);
        assertProtocol(8080, PortProtocol.HTTP_PROXY);
    }

    @Test
    void asyncScanReturnsSameConclusionAsSync() throws Exception {
        try (ServerSocket server = new ServerSocket(0)) {
            int port = server.getLocalPort();
            NmapScanner.ScanResult result = SCANNER.scanTcpPortsAsync(HOST, new int[]{port})
                    .get(30, java.util.concurrent.TimeUnit.SECONDS);

            assertEquals(1, result.getOpenPorts(), "异步扫描开放计数必须与同步口径一致");
            assertEquals(1, result.getPorts().size(), "异步扫描应返回该端口一条记录");
            NmapScanner.PortInfo info = result.getPorts().get(0);
            assertEquals(port, info.getPort());
            assertEquals("TCP", info.getProtocol());
            assertEquals(NmapScanner.PortState.OPEN, info.getState(), "异步扫描状态必须是 OPEN");
        }
    }

    @Test
    void progressScanReportsMonotonicProgressAndFinalCounts() throws Exception {
        try (ServerSocket server = new ServerSocket(0)) {
            int openPort = server.getLocalPort();
            int closedPort;
            try (ServerSocket tmp = new ServerSocket(0)) {
                closedPort = tmp.getLocalPort();
            }

            java.util.List<NmapScanner.ScanProgress> seen = new java.util.ArrayList<>();
            NmapScanner.ScanResult result = SCANNER
                    .scanWithProgress(HOST, new int[]{openPort, closedPort}, seen::add)
                    .get(30, java.util.concurrent.TimeUnit.SECONDS);

            assertEquals(2, seen.size(), "进度回调次数必须等于端口数（逐个回调）");
            assertEquals(1, seen.get(0).getScannedPorts());
            assertEquals(2, seen.get(1).getScannedPorts(), "进度扫描数必须单调递增");
            assertEquals(1, result.getOpenPorts(), "带进度扫描的开放计数必须同样只算 OPEN");
            assertEquals(2, result.getTotalPorts());
        }
    }

    @Test
    void subnetScanFindsLoopbackHost() throws Exception {
        java.util.List<NmapScanner.HostInfo> alive = SCANNER.scanSubnetAsync("127.0.0.1/32")
                .get(60, java.util.concurrent.TimeUnit.SECONDS);
        assertEquals(1, alive.size(), "127.0.0.1/32 应精确命中本机一台: " + alive);
        assertEquals(HOST, alive.get(0).getIp());
        assertTrue(alive.get(0).isAlive(), "扫到的主机必须标记为存活");
    }

    @Test
    void udpScanIsExplicitlyUnsupported() {
        UnsupportedOperationException ex = org.junit.jupiter.api.Assertions.assertThrows(
                UnsupportedOperationException.class,
                () -> SCANNER.scanUdpPorts(HOST, new int[]{53}),
                "UDP 扫描未实现时必须显式拒绝，不得以空结果冒充完成");
        assertTrue(ex.getMessage().contains("UDP"), "拒绝文案必须点名 UDP: " + ex.getMessage());
    }

    @Test
    void osDetectionIsExplicitlyUnsupported() {
        UnsupportedOperationException ex = org.junit.jupiter.api.Assertions.assertThrows(
                UnsupportedOperationException.class,
                () -> SCANNER.detectOs(HOST),
                "OS 识别未实现时必须显式拒绝，不得输出 unknown 冒充结论");
        assertTrue(ex.getMessage().contains("OS"), "拒绝文案必须点名 OS: " + ex.getMessage());
    }

    private void assertProtocol(int port, PortProtocol expected) {
        NmapScanner.ServiceInfo info = SCANNER.detectService(HOST, port);
        assertEquals(port, info.getPort());
        assertNotNull(info.getServiceProtocol(), "端口 " + port + " 必须给出应用层协议");
        assertEquals(expected, info.getServiceProtocol(),
                "端口 " + port + " 的 Rust 协议名必须对齐成 " + expected);
    }
}
