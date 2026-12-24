package com.chua.link.support;

import com.chua.common.support.network.link.LinkSocket;
import com.chua.common.support.network.link.LinkAddress;
import com.chua.common.support.network.link.LinkDevice;
import com.chua.common.support.network.link.LinkEtherType;
import com.chua.common.support.network.link.LinkFrame;
import com.chua.common.support.network.link.LinkSocketOptions;
import org.junit.jupiter.api.Test;

import java.io.IOException;
import java.nio.ByteBuffer;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

/**
 * LinkSocket 门户的 native 实现测试：能力降级、生命周期与真实 raw-frame 业务结果。
 *
 * <p>只经 common 的 {@link LinkSocket} 门户断言，
 * 不直接 new 实现类。门户入口为 {@link LinkSocket#open(LinkSocketOptions)}；业务结论是
 * 可用平台完成 socket 生命周期和 raw frame「发送→回读」闭环，不可用平台给出可解释降级；
 * 不替换网络、文件或时间依赖。验证命令：
 * {@code mvn -o -q test '-Dmaven.test.skip=false' '-DskipTests=false' '-Dtest=LinkSocketTest'}。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
class LinkSocketTest {

    @Test
    void portalOpensAndClosesOrReportsPlatformDowngrade() throws IOException {
        if (!LinkSocket.isAvailable()) {
            IOException error = assertThrows(IOException.class,
                    () -> LinkSocket.open(LinkSocketOptions.defaults("lo")));
            assertTrue(error.getMessage().contains("Npcap")
                    || error.getMessage().contains("BPF")
                    || error.getMessage().contains("CAP_NET_RAW")
                    || error.getMessage().contains("未加载")
                    || error.getMessage().contains("不可用"));
            return;
        }
        LinkDevice device = testDevice();
        try (LinkSocket socket = LinkSocket.open(LinkSocketOptions.defaults(device.name()))) {
            assertFalse(socket.isClosed());
            socket.close();
            assertTrue(socket.isClosed());
        }
    }

    @Test
    void directAndBatchFramesRoundTripOrReportsExplicitDowngrade() throws IOException {
        if (!LinkSocket.isAvailable()) {
            IOException error = assertThrows(IOException.class,
                    () -> LinkSocket.open(LinkSocketOptions.defaults("lo")));
            assertTrue(error.getMessage().contains("Npcap")
                    || error.getMessage().contains("BPF")
                    || error.getMessage().contains("CAP_NET_RAW")
                    || error.getMessage().contains("未加载")
                    || error.getMessage().contains("不可用"));
            return;
        }
        LinkDevice device = testDevice();
        LinkSocketOptions options = LinkSocketOptions.builder()
                .deviceName(device.name()).etherType(LinkEtherType.ALL).readTimeoutMillis(1000).build();
        try (LinkSocket tx = LinkSocket.open(options); LinkSocket rx = LinkSocket.open(options)) {
            LinkAddress source = tx.localAddress() == null ? LinkAddress.ZERO : tx.localAddress();
            byte[] firstPayload = "link-direct-first".getBytes(java.nio.charset.StandardCharsets.UTF_8);
            byte[] secondPayload = "link-direct-second".getBytes(java.nio.charset.StandardCharsets.UTF_8);
            LinkFrame first = new LinkFrame(LinkAddress.BROADCAST, source, 0x88B5, firstPayload);
            LinkFrame second = new LinkFrame(LinkAddress.BROADCAST, source, 0x88B6, secondPayload);
            ByteBuffer firstWire = ByteBuffer.allocateDirect(first.length());
            ByteBuffer secondWire = ByteBuffer.allocateDirect(second.length());
            first.writeTo(firstWire);
            second.writeTo(secondWire);
            firstWire.flip();
            secondWire.flip();
            assertEquals(2, tx.sendBatch(new ByteBuffer[]{firstWire, secondWire}));
            ByteBuffer receive = ByteBuffer.allocateDirect(65536);
            int[] lengths = new int[2];
            int frameCount = rx.receiveBatch(receive, lengths, 1000);
            assertEquals(2, frameCount, "batch receive must return both raw frames");
            assertEquals(first.length(), lengths[0]);
            assertEquals(second.length(), lengths[1]);
            receive.flip();
            byte[] firstRaw = new byte[lengths[0]];
            receive.get(firstRaw);
            byte[] secondRaw = new byte[lengths[1]];
            receive.get(secondRaw);
            assertEquals(first, LinkFrame.parse(firstRaw),
                    "batch receive must preserve first frame EtherType and payload");
            assertEquals(second, LinkFrame.parse(secondRaw),
                    "batch receive must preserve second frame EtherType and payload");
        }
    }

    private static LinkDevice testDevice() throws IOException {
        LinkDevice loopback = LinkDevice.find("lo");
        if (loopback != null && loopback.up()) {
            return loopback;
        }
        return LinkDevice.list().stream()
                .filter(LinkDevice::up)
                .findFirst()
                .orElseThrow(() -> new IOException("没有可用的启用网卡"));
    }
}
