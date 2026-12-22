package com.chua.link.support;

import com.chua.common.support.lang.json.Json;
import com.chua.common.support.network.link.LinkAddress;
import com.chua.common.support.network.link.LinkDevice;
import com.chua.common.support.network.link.LinkEtherType;
import com.chua.common.support.network.link.LinkFrame;
import com.chua.common.support.network.link.LinkSocket;
import com.chua.common.support.network.link.LinkSocketOptions;
import com.chua.common.support.scatter.prefilter.ScatterHostPrefilter;
import com.chua.common.support.scatter.prefilter.ScatterPrefilterRequest;
import com.chua.common.support.spi.annotations.Spi;
import com.chua.link.support.bridge.RustLinkBridge;

import java.io.IOException;
import java.net.Inet4Address;
import java.net.InetAddress;
import java.net.InterfaceAddress;
import java.net.NetworkInterface;
import java.nio.ByteBuffer;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * 基于 {@link LinkSocket} 的 ARP 预过滤：进入逐台 TCP 探活前，先按链路层是否应答剔除离线地址。
 *
 * <p>做法是标准 ARP 请求/应答：对候选网段内每个地址发一个 ARP request（以太网广播），
 * 在同一个原始 socket 上收 reply，收到即认为该地址在本 L2 段上存在。整个过程是
 * 「一次性批量发送 + 一个等待窗口内收全部应答」，实测在 /24 上是毫秒级，而不是
 * 逐台 TCP connect 的「254 ÷ 并发 × 超时」。</p>
 *
 * <p><b>只减不增且 fail-open</b>：ARP 跨不过路由器，非本网段候选原样保留；原生链路层
 * 不可用（Windows/macOS 或缺少 CAP_NET_RAW）、无可用网卡、一个应答都没收到时，
 * 一律返回空列表表示「无法判断」，调用方据此保留原候选集继续走 TCP 探活。</p>
 *
 * <p>「同网段」以**本机网卡自己的前缀**判定，不用调用方传的网段：容器/虚拟网卡常见
 * `/16` 上跑 `/24` 的请求，按请求掩码算会把真实同段地址判成不同段，一个候选都进不来。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Spi("arp")
public final class ArpScatterHostPrefilter implements ScatterHostPrefilter {

    /**
     * ARP 以太类型（IP over Ethernet 之外最常用的 L2 协议）。
     */
    private static final int ARP_HARDWARE_TYPE_ETHERNET = 1;
    private static final int ARP_OPERATION_REQUEST = 1;
    private static final int ARP_OPERATION_REPLY = 2;
    private static final int IPV4_LENGTH = 4;
    private static final int MAC_LENGTH = LinkAddress.LENGTH;

    /**
     * 单次收包缓冲：ARP 帧很小，512 字节足够且不会因残留大帧而溢出。
     */
    private static final int RECEIVE_BUFFER = 512;

    @Override
    public String name() {
        return "arp";
    }

    @Override
    public boolean available() {
        // 两条能力路径任意一条可用即可：
        //   - 链路层原始帧（Linux AF_PACKET）：可直接收发 ARP，最准确；
        //   - 邻居表（Linux /proc/net/arp、Windows GetIpNetTable、macOS sysctl）：平台覆盖更广。
        // 不能用单一能力判定——旧版原生库缺某个导出时会整体失效。
        return safeLinkSocket() || safeNeighborSupported();
    }

    /**
     * 链路层原始帧能力（仅 Linux；原生库异常时按不可用处理）。
     *
     * @return true 表示可用
     */
    private static boolean safeLinkSocket() {
        try {
            return LinkSocket.isAvailable();
        } catch (Throwable e) {
            return false;
        }
    }

    /**
     * 平台邻居表能力（原生库异常时按不可用处理）。
     *
     * @return true 表示可用
     */
    private static boolean safeNeighborSupported() {
        try {
            return RustLinkBridge.isLoaded() && RustLinkBridge.neighborSupported();
        } catch (Throwable e) {
            return false;
        }
    }

    @Override
    public List<String> filter(ScatterPrefilterRequest request) {
        if (request == null || request.hosts().isEmpty()) {
            return List.of();
        }
        if (!available()) {
            // 平台不支持或原生库缺失：交给调用方保留原集
            return List.of();
        }
        InterfaceBinding binding = selectBinding(request);
        if (binding == null) {
            return List.of();
        }
        // 同广播域校验：ARP 跨不过路由器，非本网段候选原样保留
        List<String> inScope = new ArrayList<>();
        List<String> outOfScope = new ArrayList<>();
        for (String host : request.hosts()) {
            if (binding.contains(host)) {
                inScope.add(host);
            } else {
                outOfScope.add(host);
            }
        }
        if (inScope.isEmpty()) {
            return List.of();
        }

        long budget = request.timeoutMillis() > 0 ? request.timeoutMillis() : 300L;
        Map<String, LinkAddress> answers;
        try {
            answers = resolve(binding, inScope, (int) Math.min(Math.max(budget, 50L), 2000L));
        } catch (IOException | RuntimeException e) {
            return List.of();
        }
        // 本机地址恒存在：邻居表与 ARP 应答都不会包含自身
        for (String local : localAddresses()) {
            answers.putIfAbsent(local, LinkAddress.ZERO);
        }
        if (answers.isEmpty()) {
            return List.of();
        }
        List<String> kept = new ArrayList<>(request.hosts().size());
        for (String host : request.hosts()) {
            if (answers.containsKey(host) || outOfScope.contains(host)) {
                kept.add(host);
            }
        }
        // 没有缩小就没有收益：报「无法判断」，免得调用方做一次无意义的替换
        return kept.size() >= request.hosts().size() ? List.of() : kept;
    }

    /**
     * 本机所有 IPv4 地址。
     *
     * <p>邻居表与 ARP 应答都不会记录自身，但本机显然「存在」——必须显式计入，
     * 否则预过滤会把本机剔除（实测 Windows 上正是漏了这一个地址）。</p>
     *
     * @return 本机 IPv4 集合
     */
    private static List<String> localAddresses() {
        List<String> locals = new ArrayList<>();
        try {
            for (NetworkInterface nic : java.util.Collections.list(NetworkInterface.getNetworkInterfaces())) {
                for (InterfaceAddress address : nic.getInterfaceAddresses()) {
                    InetAddress local = address.getAddress();
                    if (local instanceof Inet4Address) {
                        locals.add(local.getHostAddress());
                    }
                }
            }
        } catch (Exception e) {
            return List.of();
        }
        return locals;
    }

    /**
     * 发送 ARP 请求并收集应答。
     *
     * @param binding    网卡与本地地址
     * @param hosts      本网段内的候选地址
     * @param timeoutMs  等待应答的窗口
     * @return 有应答的地址 → MAC（保序，与发送顺序一致）
     * @throws IOException 打开/收发链路层 socket 失败
     */
    private Map<String, LinkAddress> resolve(InterfaceBinding binding, List<String> hosts, int timeoutMs)
            throws IOException {
        // 优先用链路层原始帧（Linux）：能直接收发 ARP，结果最准确。
        if (binding.device != null && LinkSocket.isAvailable()) {
            Map<String, LinkAddress> raw = resolveByLinkSocket(binding, hosts, timeoutMs);
            if (!raw.isEmpty()) {
                return raw;
            }
        }
        // 回落到邻居表（Linux /proc/net/arp、Windows GetIpNetTable、macOS sysctl）：
        // 先 UDP 触发一遍解析，再读表；只保留有真实 MAC 的条目。
        return resolveByNeighborTable(hosts, timeoutMs);
    }

    /**
     * 用链路层原始帧发 ARP request 并收 reply（Linux AF_PACKET）。
     *
     * @param binding   网卡与本地地址
     * @param hosts     候选地址
     * @param timeoutMs 等待窗口
     * @return 有应答的地址 → MAC
     * @throws IOException 打开/收发失败
     */
    private Map<String, LinkAddress> resolveByLinkSocket(InterfaceBinding binding, List<String> hosts,
                                                         int timeoutMs) throws IOException {
        LinkSocketOptions options = new LinkSocketOptions(
                binding.device.name(), LinkEtherType.ARP, false, Math.min(timeoutMs, 200));
        Map<String, LinkAddress> answers = new LinkedHashMap<>();
        try (LinkSocket socket = LinkSocket.open(options)) {
            LinkAddress localMac = socket.localAddress();
            if (localMac == null) {
                return answers;
            }
            for (String host : hosts) {
                byte[] target = ipv4Bytes(host);
                if (target == null) {
                    continue;
                }
                socket.send(LinkAddress.BROADCAST, LinkEtherType.ARP,
                        arpRequest(localMac, binding.localAddress, target));
            }
            // 一次性收齐：窗口内反复收帧，直到超时或全部候选都有应答
            long deadline = System.currentTimeMillis() + timeoutMs;
            while (answers.size() < hosts.size() && System.currentTimeMillis() < deadline) {
                int remaining = (int) Math.max(1L, deadline - System.currentTimeMillis());
                LinkFrame frame = socket.receive(Math.min(remaining, 100));
                if (frame == null) {
                    continue;
                }
                if (frame.etherType() != LinkEtherType.ARP) {
                    continue;
                }
                String senderIp = arpReplySenderIp(frame.payload());
                if (senderIp != null && hosts.contains(senderIp)) {
                    answers.putIfAbsent(senderIp, frame.source());
                }
            }
        }
        return answers;
    }

    /**
     * 用系统邻居表判定存在性（Windows GetIpNetTable、Linux /proc/net/arp、macOS sysctl）。
     *
     * <p>实现会先 UDP 触发一轮 ARP 解析，再一次性读表——触发很便宜（一次 send），
     * 读表在毫秒级，远快于逐台 TCP connect 等超时。</p>
     *
     * @param hosts     候选地址
     * @param timeoutMs 触发后等待表回填的窗口
     * @return 有真实 MAC 的地址 → 占位 LinkAddress（本路径不关心 MAC 值）
     */
    private Map<String, LinkAddress> resolveByNeighborTable(List<String> hosts, int timeoutMs) {
        Map<String, LinkAddress> answers = new LinkedHashMap<>();
        if (!safeNeighborSupported()) {
            // 原生库缺该导出（如旧版 .so）或平台不支持：交给调用方走其它路径
            return answers;
        }
        String json;
        try {
            json = RustLinkBridge.neighborProbe(Json.toJson(hosts), Math.min(timeoutMs, 500));
        } catch (Throwable e) {
            return answers;
        }
        if (json == null || json.isEmpty()) {
            return answers;
        }
        try {
            List<ArpNeighbor> neighbors = Json.fromJsonToList(json, ArpNeighbor.class);
            if (neighbors == null) {
                return answers;
            }
            for (ArpNeighbor neighbor : neighbors) {
                if (neighbor != null && neighbor.getIp() != null && hosts.contains(neighbor.getIp())) {
                    answers.putIfAbsent(neighbor.getIp(), LinkAddress.ZERO);
                }
            }
        } catch (Throwable e) {
            return new LinkedHashMap<>();
        }
        return answers;
    }

    /**
     * 构造 28 字节 ARP 请求载荷（Ethernet/IPv4）。
     *
     * @param senderMac   本机 MAC
     * @param senderIp    本机 IPv4
     * @param targetIp    目标 IPv4（4 字节）
     * @return ARP 载荷
     */
    private static byte[] arpRequest(LinkAddress senderMac, byte[] senderIp, byte[] targetIp) {
        ByteBuffer buffer = ByteBuffer.allocate(28);
        buffer.putShort((short) ARP_HARDWARE_TYPE_ETHERNET);
        buffer.putShort((short) LinkEtherType.IPV4);
        buffer.put((byte) MAC_LENGTH);
        buffer.put((byte) IPV4_LENGTH);
        buffer.putShort((short) ARP_OPERATION_REQUEST);
        buffer.put(senderMac.toBytes());
        buffer.put(senderIp);
        buffer.put(new byte[MAC_LENGTH]);
        buffer.put(targetIp);
        return buffer.array();
    }

    /**
     * 从 ARP 载荷中取回复方的 IPv4（仅接受 IPv4/以太网、操作码为 reply 的帧）。
     *
     * @param payload ARP 载荷
     * @return 发送方 IPv4 点分十进制；不匹配返回 null
     */
    private static String arpReplySenderIp(byte[] payload) {
        if (payload == null || payload.length < 28) {
            return null;
        }
        ByteBuffer buffer = ByteBuffer.wrap(payload);
        if (buffer.getShort() != ARP_HARDWARE_TYPE_ETHERNET
                || Short.toUnsignedInt(buffer.getShort()) != LinkEtherType.IPV4) {
            return null;
        }
        if (Byte.toUnsignedInt(buffer.get()) != MAC_LENGTH
                || Byte.toUnsignedInt(buffer.get()) != IPV4_LENGTH) {
            return null;
        }
        if (buffer.getShort() != ARP_OPERATION_REPLY) {
            return null;
        }
        buffer.position(buffer.position() + MAC_LENGTH);
        byte[] senderIp = new byte[IPV4_LENGTH];
        buffer.get(senderIp);
        return (senderIp[0] & 0xff) + "." + (senderIp[1] & 0xff) + "."
                + (senderIp[2] & 0xff) + "." + (senderIp[3] & 0xff);
    }

    /**
     * 选出承载候选网段的网卡（同时给出该网卡上的本机 IPv4）。
     *
     * @param request 预过滤请求
     * @return 网卡绑定；找不到返回 null
     */
    private static InterfaceBinding selectBinding(ScatterPrefilterRequest request) {
        try {
            for (NetworkInterface nic : java.util.Collections.list(NetworkInterface.getNetworkInterfaces())) {
                if (!nic.isUp() || nic.isLoopback()) {
                    continue;
                }
                LinkDevice device = LinkDevice.find(nic.getName());
                if (device == null || device.macAddress() == null) {
                    continue;
                }
                for (InterfaceAddress address : nic.getInterfaceAddresses()) {
                    InetAddress local = address.getAddress();
                    if (!(local instanceof Inet4Address) || local.isLoopbackAddress()) {
                        continue;
                    }
                    byte[] localBytes = local.getAddress();
                    int prefix = address.getNetworkPrefixLength();
                    // 同域判定一律用「本网卡自己的网段」：请求里传的 localSubnet 可能比
                    // 网卡真实前缀更窄（容器常见 /16 网卡配 /24 请求），用它做掩码会把
                    // 真实同段地址判成不同段，最终一个候选都进不来。
                    String scope = cidr(localBytes, prefix);
                    InterfaceBinding binding = new InterfaceBinding(device, localBytes, scope);
                    for (String host : request.hosts()) {
                        if (binding.contains(host)) {
                            return binding;
                        }
                    }
                }
            }
        } catch (Exception e) {
            return null;
        }
        return null;
    }

    /**
     * 以「本机地址/前缀」拼出 CIDR 文本。
     *
     * @param address 本机 IPv4（4 字节）
     * @param prefix  前缀长度
     * @return CIDR
     */
    private static String cidr(byte[] address, int prefix) {
        return (address[0] & 0xff) + "." + (address[1] & 0xff) + "."
                + (address[2] & 0xff) + "." + (address[3] & 0xff) + "/" + prefix;
    }

    /**
     * IPv4 文本转 4 字节。
     *
     * @param ip 点分十进制
     * @return 4 字节；非法返回 null
     */
    private static byte[] ipv4Bytes(String ip) {
        String[] octets = ip.split("\\.");
        if (octets.length != IPV4_LENGTH) {
            return null;
        }
        byte[] bytes = new byte[IPV4_LENGTH];
        for (int i = 0; i < IPV4_LENGTH; i++) {
            try {
                int value = Integer.parseInt(octets[i]);
                if (value < 0 || value > 255) {
                    return null;
                }
                bytes[i] = (byte) value;
            } catch (NumberFormatException e) {
                return null;
            }
        }
        return bytes;
    }

    /**
     * 网卡与本地 IPv4 的绑定，附带同网段判定。
     *
     * @param device       链路层网卡
     * @param localAddress 本机 IPv4（4 字节）
     * @param cidr         判定用的 CIDR
     */
    static record InterfaceBinding(LinkDevice device, byte[] localAddress, String cidr) {

        /**
         * 判断地址是否与本机同段。
         *
         * @param host 候选地址
         * @return true 表示同段
         */
        boolean contains(String host) {
            byte[] candidate = ipv4Bytes(host);
            if (candidate == null) {
                return false;
            }
            long mask = mask(cidr);
            return mask >= 0 && (toLong(candidate) & mask) == (toLong(localAddress) & mask);
        }

        /**
         * 由 CIDR 计算掩码。
         *
         * @param cidr CIDR 文本
         * @return 掩码；非法返回 -1
         */
        private static long mask(String cidr) {
            String[] parts = cidr.trim().split("/");
            if (parts.length != 2) {
                return -1L;
            }
            try {
                int prefix = Integer.parseInt(parts[1].trim());
                if (prefix < 0 || prefix > 32) {
                    return -1L;
                }
                // 必须限定在 32 位内：不截断时 ~0L << (32-prefix) 会带出高 32 位，
                // 与只有 32 位有效位的地址相与永远不等（实测所有同段地址都判为 false）。
                return prefix == 0 ? 0L : (0xFFFFFFFFL & (~0L << (32 - prefix)));
            } catch (NumberFormatException e) {
                return -1L;
            }
        }

        /**
         * IPv4 4 字节转 long。
         *
         * @param bytes 4 字节
         * @return 无符号 32 位值
         */
        private static long toLong(byte[] bytes) {
            long value = 0L;
            for (byte b : bytes) {
                value = (value << 8) | (b & 0xffL);
            }
            return value;
        }
    }
}
