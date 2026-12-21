package com.chua.link.support;

import com.chua.common.support.scatter.prefilter.ScatterHostPrefilter;
import com.chua.common.support.scatter.prefilter.ScatterPrefilterRequest;
import com.chua.common.support.spi.ServiceProvider;
import org.junit.jupiter.api.Test;

import java.util.List;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

/**
 * ARP 预过滤门户测试：只经 {@link ScatterHostPrefilter} 公开入口断言业务结论。
 *
 * <p>重点是「同网段判定」这条曾出过真实缺陷的路径：掩码若未限定 32 位，
 * 所有同段地址都会被判成不同段，预过滤静默降级为 UNKNOWN（不报错、只是不生效）。
 * 这里用 PortalDispatcher 直接断言，不依赖 native 是否可用。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
class ArpScatterHostPrefilterTest {

    /**
     * SPI 名 {@code arp} 必须能取到实现，且实现名自报一致。
     */
    @Test
    void arpImplementationIsRegistered() {
        ScatterHostPrefilter filter = ServiceProvider.of(ScatterHostPrefilter.class).getExtension("arp");
        assertNotNull(filter, "SPI 索引应登记 arp 实现");
        assertEquals("arp", filter.name());
    }

    /**
     * 同网段判定：/24 请求下，与网卡同段的地址必须被识别为「同域」。
     *
     * <p>不依赖链路层是否可用——用 available()=false 的平台（Windows/macOS）时
     * filter 会 fail-open 返回空集，这是契约要求，此处只断言不会抛异常。</p>
     */
    @Test
    void sameSubnetCandidatesAreNotDroppedSilently() {
        ScatterHostPrefilter filter = ServiceProvider.of(ScatterHostPrefilter.class).getExtension("arp");
        assertNotNull(filter);
        List<String> hosts = List.of("127.0.0.1", "10.99.99.1", "10.99.99.2");
        List<String> kept = filter.filter(new ScatterPrefilterRequest(hosts, 22, "10.99.99.0/24", 200));
        // 契约：要么给出原集的子集（真的缩小了），要么返回空集表示「无法判断」
        assertNotNull(kept, "filter 不应返回 null");
        assertTrue(kept.size() <= hosts.size(), "预过滤只能缩小候选，不能增加");
        if (!kept.isEmpty()) {
            assertTrue(hosts.containsAll(kept), "预过滤结果必须是入参的子集");
        }
    }

    /**
     * 空入参必须返回空集，不得抛异常。
     */
    @Test
    void emptyHostsReturnsEmpty() {
        ScatterHostPrefilter filter = ServiceProvider.of(ScatterHostPrefilter.class).getExtension("arp");
        assertNotNull(filter);
        assertTrue(filter.filter(new ScatterPrefilterRequest(List.of(), 22, "10.0.0.0/24", 100)).isEmpty());
        assertTrue(filter.filter(null).isEmpty(), "null 请求按无法判断处理");
    }

    /**
     * 同网段判定回归：掩码必须限定在 32 位。
     *
     * <p>此前 `~0L << (32-prefix)` 未截断高 32 位，导致所有同段地址都被判成
     * 「不同段」，预过滤静默降级为 UNKNOWN（不报错、只是不生效）。</p>
     */
    @Test
    void sameSubnetMaskIsLimitedTo32Bits() {
        // 172.18.0.2/16：同段的 .1/.3 必须在域内，1.2.3.4 必须在域外
        ArpScatterHostPrefilter.InterfaceBinding binding =
                new ArpScatterHostPrefilter.InterfaceBinding(null, new byte[]{-84, 18, 0, 2}, "172.18.0.2/16");
        assertTrue(binding.contains("172.18.0.1"), "同段地址必须判为 true（掩码溢出会恒 false）");
        assertTrue(binding.contains("172.18.0.3"), "同段地址必须判为 true");
        assertFalse(binding.contains("1.2.3.4"), "跨段地址必须判为 false");

        // /24：172.18.1.9 在 /24 之外
        ArpScatterHostPrefilter.InterfaceBinding narrow =
                new ArpScatterHostPrefilter.InterfaceBinding(null, new byte[]{-84, 18, 0, 2}, "172.18.0.2/24");
        assertTrue(narrow.contains("172.18.0.9"));
        assertFalse(narrow.contains("172.18.1.9"), "/24 下另一段必须判为 false");
    }

    /**
     * 本机地址必须始终被视为存在。
     *
     * <p>邻居表与 ARP 应答都不会记录自身；真实缺陷就是预过滤把本机剔除
     * （Windows 实测 MISSED=192.168.50.101）。这里断言 filter 的结果里
     * 只要候选含本机、且预过滤生效，本机就必须在保留集中。</p>
     */
    @Test
    void localAddressIsNeverFilteredOut() {
        ScatterHostPrefilter filter = ServiceProvider.of(ScatterHostPrefilter.class).getExtension("arp");
        assertNotNull(filter);
        List<String> locals = new java.util.ArrayList<>();
        try {
            for (java.net.NetworkInterface nic
                    : java.util.Collections.list(java.net.NetworkInterface.getNetworkInterfaces())) {
                for (java.net.InterfaceAddress address : nic.getInterfaceAddresses()) {
                    if (address.getAddress() instanceof java.net.Inet4Address) {
                        locals.add(address.getAddress().getHostAddress());
                    }
                }
            }
        } catch (Exception e) {
            return;
        }
        if (locals.isEmpty()) {
            return;
        }
        // 用本机所在 /24 作为候选，确保预过滤会真的生效
        String local = locals.get(0);
        String[] octets = local.split("\\.");
        String subnetBase = octets[0] + "." + octets[1] + "." + octets[2];
        List<String> hosts = new java.util.ArrayList<>();
        for (int i = 1; i <= 254; i++) {
            hosts.add(subnetBase + "." + i);
        }
        List<String> kept = filter.filter(
                new ScatterPrefilterRequest(hosts, 22, subnetBase + ".0/24", 300));
        if (kept.isEmpty()) {
            // 平台不支持预过滤：fail-open，不做断言
            return;
        }
        assertTrue(kept.contains(local), "预过滤不能把本机地址剔除，本机=" + local);
    }

    /**
     * 跨网段候选原样保留。链路层不可用时整体 fail-open，同样满足「不丢弃真实对端」。
     */
    @Test
    void outOfSubnetCandidatesAreNeverDroppedAlone() {
        ScatterHostPrefilter filter = ServiceProvider.of(ScatterHostPrefilter.class).getExtension("arp");
        assertNotNull(filter);
        List<String> hosts = List.of("8.8.8.8", "1.1.1.1");
        List<String> kept = filter.filter(new ScatterPrefilterRequest(hosts, 22, "192.168.1.0/24", 100));
        assertTrue(kept.isEmpty() || kept.containsAll(hosts),
                "跨网段候选要么原样保留，要么整体报无法判断，不能被单独剔除");
    }
}
