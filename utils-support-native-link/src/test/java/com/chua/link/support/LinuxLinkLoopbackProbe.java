package com.chua.link.support;

import com.chua.common.support.network.link.LinkAddress;
import com.chua.common.support.network.link.LinkDevice;
import com.chua.common.support.network.link.LinkEtherType;
import com.chua.common.support.network.link.LinkFrame;
import com.chua.common.support.network.link.LinkSocket;
import com.chua.common.support.network.link.LinkSocketOptions;
import com.chua.common.support.network.link.LinkVlanTag;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Arrays;
import java.util.List;

/**
 * Linux root/CAP_NET_RAW 链路层原始帧回环探针：在 lo 上打开两个 AF_PACKET socket，
 * 发送自定义 EtherType 帧与带 VLAN 标签的帧，验证对端 socket 收到完全一致的 LinkFrame。
 *
 * <p>本类不是 JUnit 用例（无 @Test），用于在 Linux/容器内手工验证原生链路层实现：</p>
 * <pre>{@code
 * java --enable-native-access=ALL-UNNAMED -cp "<module jar>:<common-starter jar>:<slf4j>" \
 *      com.chua.link.support.LinuxLinkLoopbackProbe
 * }</pre>
 */
public class LinuxLinkLoopbackProbe {
    public static void main(String[] args) throws Exception {
        System.out.println("UID=" + System.getProperty("user.name") + " JAVA=" + System.getProperty("java.version"));
        String status = Files.readString(Path.of("/proc/self/status"), StandardCharsets.UTF_8);
        String capLine = status.lines().filter(l -> l.startsWith("CapEff:")).findFirst().orElse("CapEff: 0");
        System.out.println(capLine);
        long cap = Long.parseUnsignedLong(capLine.substring("CapEff:".length()).trim(), 16);
        boolean netRaw = (cap & (1L << 13)) != 0;
        System.out.println("CAP_NET_RAW=" + netRaw);
        if (!netRaw) {
            throw new IllegalStateException("探针需要 CAP_NET_RAW");
        }

        List<LinkDevice> devices = LinkDevice.list();
        System.out.println("DEVICES=" + devices.size());
        LinkDevice loDev = LinkDevice.find("lo");
        System.out.println("LO_DEVICE=" + loDev);

        System.out.println("AVAILABLE=" + LinkSocket.isAvailable());
        if (!LinkSocket.isAvailable()) {
            throw new IllegalStateException("LinkSocket 不可用，原生库未加载或平台不支持");
        }

        LinkSocketOptions options = LinkSocketOptions.builder()
                .deviceName("lo")
                .etherType(LinkEtherType.ALL)
                .promiscuous(false)
                .readTimeoutMillis(1000)
                .build();
        try (LinkSocket tx = LinkSocket.open(options); LinkSocket rx = LinkSocket.open(options)) {
            System.out.println("OPEN_OK txClosed=" + tx.isClosed() + " localMac=" + tx.localAddress());

            LinkAddress src = tx.localAddress() == null ? LinkAddress.ZERO : tx.localAddress();
            byte[] payload = ("link-loopback-" + System.nanoTime()).getBytes(StandardCharsets.UTF_8);
            LinkFrame out = new LinkFrame(LinkAddress.BROADCAST, src, 0x88B5, payload);
            tx.send(out);
            System.out.println("SENT_RAW len=" + out.length() + " etherType=" + LinkEtherType.name(out.etherType()));

            LinkFrame inbound = null;
            for (int i = 0; i < 12 && inbound == null; i++) {
                LinkFrame frame = rx.receive(500);
                if (frame != null) {
                    System.out.println("RECV_CANDIDATE " + frame);
                    if (frame.etherType() == 0x88B5 && Arrays.equals(frame.payload(), payload)) {
                        inbound = frame;
                    }
                }
            }
            if (inbound == null) {
                throw new IllegalStateException("lo 回环未收到自定义 EtherType 帧");
            }
            if (!inbound.destination().equals(out.destination()) || !inbound.source().equals(out.source())) {
                throw new IllegalStateException("回环帧源/目的 MAC 不一致: " + inbound);
            }
            System.out.println("RAW_LOOPBACK_OK payloadLen=" + inbound.payloadLength());

            // 带 VLAN 标签的帧回环（内核剥离为元数据，由 PACKET_AUXDATA 还原）
            byte[] vlanPayload = ("vlan-" + System.nanoTime()).getBytes(StandardCharsets.UTF_8);
            LinkVlanTag vlan = new LinkVlanTag(LinkVlanTag.TPID_DOT1Q, 100, 3, false);
            LinkFrame vlanFrame = new LinkFrame(LinkAddress.BROADCAST, src, LinkEtherType.IPV4,
                    List.of(vlan), vlanPayload);
            tx.send(vlanFrame);
            LinkFrame vlanInbound = null;
            for (int i = 0; i < 12 && vlanInbound == null; i++) {
                LinkFrame frame = rx.receive(500);
                if (frame != null) {
                    System.out.println("VLAN_CANDIDATE " + frame);
                }
                if (frame != null && frame.isVlanTagged() && frame.vlanTags().equals(List.of(vlan))
                        && Arrays.equals(frame.payload(), vlanPayload)) {
                    vlanInbound = frame;
                }
            }
            if (vlanInbound == null) {
                throw new IllegalStateException("lo 回环未收到 VLAN 帧");
            }
            System.out.println("VLAN_LOOPBACK_OK tags=" + vlanInbound.vlanTags());

            // 便捷 send：自动以本机 MAC 作为源地址
            byte[] shortPayload = "short-send".getBytes(StandardCharsets.UTF_8);
            tx.send(LinkAddress.BROADCAST, 0x88B6, shortPayload);
            LinkFrame shortInbound = null;
            for (int i = 0; i < 12 && shortInbound == null; i++) {
                LinkFrame frame = rx.receive(500);
                if (frame != null) {
                    System.out.println("SHORT_CANDIDATE " + frame);
                }
                if (frame != null && frame.etherType() == 0x88B6
                        && Arrays.equals(frame.payload(), shortPayload)) {
                    shortInbound = frame;
                }
            }
            if (shortInbound == null) {
                throw new IllegalStateException("lo 回环未收到便捷 send 帧");
            }
            System.out.println("CONVENIENCE_SEND_OK src=" + shortInbound.source());

            // 超时语义：无帧时返回 null
            LinkFrame timeout = rx.receive(100);
            System.out.println("TIMEOUT_RESULT=" + timeout);
            if (timeout != null) {
                throw new IllegalStateException("超时应返回 null，实际收到: " + timeout);
            }
            System.out.println("TIMEOUT_OK");

            // 混杂模式动态开关（lo 上不要求实际抓到额外流量，只验证 syscall 不失败）
            tx.setPromiscuous(true);
            tx.setPromiscuous(false);
            System.out.println("PROMISC_TOGGLE_OK");
        }
        // 已关闭 socket 再 receive 必须抛 IOException
        LinkSocketOptions quick = LinkSocketOptions.defaults("lo");
        LinkSocket closed = LinkSocket.open(quick);
        closed.close();
        closed.close();
        try {
            closed.receive(10);
            throw new IllegalStateException("关闭后 receive 应抛 IOException");
        } catch (java.io.IOException expected) {
            System.out.println("CLOSED_REJECT_OK: " + expected.getMessage());
        }
        System.out.println("LIVE_LINK_OK");
    }
}
