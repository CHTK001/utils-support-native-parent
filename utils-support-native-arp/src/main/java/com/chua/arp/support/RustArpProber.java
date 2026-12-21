package com.chua.arp.support;

import com.chua.arp.support.bridge.RustArpBridge;
import com.chua.common.support.lang.json.Json;

import java.util.ArrayList;
import java.util.List;

/**
 * ARP 邻居探活的原生入口（供 scatter 的 route 预过滤使用）。
 *
 * <p>只回答「这个地址在本机 L2 网段上是否存在」，不回答「服务是否可用」。
 * 调用方必须把它当**只减不增**的过滤器：返回空表示无法判断，应保留原候选集。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
public final class RustArpProber {

    private RustArpProber() {
    }

    /**
     * 原生库是否可用（库已加载 **且** 当前平台支持低成本读邻居表）。
     *
     * <p>Windows / macOS 上库能加载但没有可用实现，这里必须返回 {@code false}，
     * 否则调用方会白付一次注定返回「未知」的调用（实测 Windows 上 1.3s）。</p>
     *
     * @return true 表示可用
     */
    public static boolean available() {
        try {
            return RustArpBridge.isLoaded() && RustArpBridge.isSupported();
        } catch (Throwable e) {
            return false;
        }
    }

    /**
     * 探测一批地址的链路层存在性。
     *
     * @param hosts       地址列表（IPv4 点分十进制）
     * @param timeoutMs   等待预算毫秒
     * @return 有回应的地址（保持入参顺序）；原生不可用/调用失败时返回 {@code null}
     */
    public static List<String> probe(List<String> hosts, int timeoutMs) {
        if (hosts == null || hosts.isEmpty()) {
            return List.of();
        }
        if (!available()) {
            return null;
        }
        try {
            String json = RustArpBridge.probeNeighbors(Json.toJson(hosts), Math.max(50, timeoutMs));
            if (json == null || json.isEmpty()) {
                return null;
            }
            List<ArpNeighbor> neighbors = Json.fromJsonToList(json, ArpNeighbor.class);
            if (neighbors == null) {
                return null;
            }
            java.util.Set<String> alive = new java.util.HashSet<>();
            for (ArpNeighbor neighbor : neighbors) {
                if (neighbor != null && neighbor.getIp() != null) {
                    alive.add(neighbor.getIp());
                }
            }
            List<String> result = new ArrayList<>(alive.size());
            for (String host : hosts) {
                if (alive.contains(host)) {
                    result.add(host);
                }
            }
            return result;
        } catch (Throwable e) {
            return null;
        }
    }

    /**
     * 原生库版本。
     *
     * @return 版本串；不可用返回 null
     */
    public static String version() {
        try {
            return available() ? RustArpBridge.getVersion() : null;
        } catch (Throwable e) {
            return null;
        }
    }
}
