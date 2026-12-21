package com.chua.arp.support;

import com.chua.common.support.scatter.prefilter.ScatterHostPrefilter;
import com.chua.common.support.scatter.prefilter.ScatterPrefilterRequest;
import com.chua.common.support.spi.annotations.Spi;

import java.util.ArrayList;
import java.util.List;

/**
 * {@link ScatterHostPrefilter} 的 ARP 实现：进入逐台 TCP 探活前，先按链路层存在性剔除离线地址。
 *
 * <p><b>只减不增</b>：命中集合是候选集的子集，且只在真的缩小了候选时才返回；
 * 无法判断（原生不可用、邻居表为空、候选与本机不同广播域）一律返回空列表 ——
 * 调用方据此保留原集并继续走 TCP 探活。跨路由的 peer 不会出现在邻居表里，
 * 若在这里直接「查不到就剔除」，会把真实对端全部丢掉且不报任何错。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Spi("arp")
public final class ArpScatterHostPrefilter implements ScatterHostPrefilter {

    @Override
    public String name() {
        return "arp";
    }

    @Override
    public boolean available() {
        return RustArpProber.available();
    }

    @Override
    public List<String> filter(ScatterPrefilterRequest request) {
        if (request == null || request.hosts().isEmpty()) {
            return List.of();
        }
        List<String> candidates = request.hosts();
        // 同广播域校验：ARP 跨不过路由器，非本网段候选必须原样保留
        List<String> inScope = request.localSubnet() == null || request.localSubnet().isBlank()
                ? candidates : sameSubnet(candidates, request.localSubnet());
        List<String> outOfScope = new ArrayList<>(candidates);
        outOfScope.removeAll(inScope);
        if (inScope.isEmpty()) {
            return List.of();
        }

        int timeout = (int) Math.max(50L, Math.min(request.timeoutMillis() <= 0 ? 300L : request.timeoutMillis(), 1000L));
        List<String> hit = RustArpProber.probe(inScope, timeout);
        if (hit == null || hit.isEmpty()) {
            // 无法判断：交给调用方保留原集
            return List.of();
        }
        List<String> kept = new ArrayList<>(candidates.size());
        for (String host : candidates) {
            if (hit.contains(host) || outOfScope.contains(host)) {
                kept.add(host);
            }
        }
        // 没有缩小就直接报「无法判断」，免得调用方做一次无意义的替换
        return kept.size() >= candidates.size() ? List.of() : kept;
    }

    /**
     * 判断候选是否与本机同网段（仅 IPv4 /24 及更细的前缀；更宽的前缀按同段处理）。
     *
     * @param hosts 候选地址
     * @param cidr  本机网段（如 192.168.1.0/24）
     * @return 同网段的候选（保序）
     */
    private static List<String> sameSubnet(List<String> hosts, String cidr) {
        String[] parts = cidr.trim().split("/");
        if (parts.length != 2) {
            return hosts;
        }
        long base;
        int prefix;
        try {
            base = ipToLong(parts[0].trim());
            prefix = Integer.parseInt(parts[1].trim());
        } catch (Exception e) {
            return hosts;
        }
        if (prefix < 0 || prefix > 32) {
            return hosts;
        }
        long mask = prefix == 0 ? 0L : (~0L << (32 - prefix));
        List<String> same = new ArrayList<>();
        for (String host : hosts) {
            try {
                if ((ipToLong(host) & mask) == (base & mask)) {
                    same.add(host);
                }
            } catch (Exception ignored) {
                // 非法地址不参与过滤（保持原样，交给 TCP 探活处理）
            }
        }
        return same;
    }

    /**
     * IPv4 点分十进制转 long。
     *
     * @param ip 地址
     * @return 无符号 32 位值
     */
    private static long ipToLong(String ip) {
        String[] octets = ip.split("\\.");
        if (octets.length != 4) {
            throw new IllegalArgumentException("非法 IPv4: " + ip);
        }
        long value = 0L;
        for (String octet : octets) {
            int v = Integer.parseInt(octet);
            if (v < 0 || v > 255) {
                throw new IllegalArgumentException("非法 IPv4: " + ip);
            }
            value = (value << 8) | v;
        }
        return value;
    }
}
