package com.chua.link.support.bridge;

import java.io.File;
import java.io.IOException;
import java.util.Arrays;
import java.util.concurrent.TimeUnit;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * native-link CI 冒烟：独立的最小 JNI 桥接声明（不依赖 common-starter / Maven 仓库），
 * 加载 workflow 产出的 librust_link.so，并在 root 下通过 lo 验证原始帧与 802.1Q VLAN 回环。
 *
 * <p>类名与方法签名必须与主模块 {@code com.chua.link.support.bridge.RustLinkBridge} 的
 * native 声明一致，否则 JNI 符号解析不到。</p>
 */
public final class RustLinkBridge {

    private RustLinkBridge() {
    }

    static native boolean isSupported();

    static native String getVersion();

    static native boolean neighborSupported();

    static native String neighborProbe(String triggerJson, int waitMs);

    static native long openSocket(String interfaceName, int protocol, boolean promiscuous)
            throws IOException;

    static native int sendFrame(long handle, byte[] frame) throws IOException;

    static native byte[] receiveFrame(long handle, int timeoutMillis) throws IOException;

    static native void setPromiscuous(long handle, boolean enabled) throws IOException;

    static native void closeSocket(long handle) throws IOException;

    /**
     * 邻居表冒烟：对默认网关与回环触发一轮解析，断言返回是合法 JSON 数组且不抛错。
     *
     * <p>CI runner 上没有同网段对端，不能断言「命中某个 IP」；这里验证的是
     * 「能力可用、调用不崩、返回结构可解析」，真实命中率由本地多节点验收覆盖。</p>
     */
    private static void neighborSmoke() {
        String localIpv4 = null;
        try {
            for (java.net.NetworkInterface nic
                    : java.util.Collections.list(java.net.NetworkInterface.getNetworkInterfaces())) {
                if (!nic.isUp() || nic.isLoopback()) {
                    continue;
                }
                for (java.net.InterfaceAddress address : nic.getInterfaceAddresses()) {
                    if (address.getAddress() instanceof java.net.Inet4Address) {
                        localIpv4 = address.getAddress().getHostAddress();
                        break;
                    }
                }
                if (localIpv4 != null) {
                    break;
                }
            }
        } catch (Exception e) {
            throw new IllegalStateException("枚举网卡失败: " + e.getMessage(), e);
        }
        if (localIpv4 == null) {
            throw new IllegalStateException("runner 上没有非回环 IPv4，无法验证邻居表");
        }
        String[] octets = localIpv4.split("\\.");
        // 对同 /24 的 1、本机、254 各触发一次，覆盖面足够且不造成大流量
        String trigger = "[\"" + octets[0] + "." + octets[1] + "." + octets[2] + ".1\",\""
                + localIpv4 + "\",\"" + octets[0] + "." + octets[1] + "." + octets[2] + ".254\"]";
        String json = neighborProbe(trigger, 300);
        if (json == null || !json.trim().startsWith("[") || !json.trim().endsWith("]")) {
            throw new IllegalStateException("邻居表返回结构非法: " + json);
        }
        System.out.println("NEIGHBOR_SMOKE_OK local=" + localIpv4 + " result=" + json);
    }

    /**
     * macOS 真机冒烟：读取系统默认 IPv4 网关，触发 ARP 解析，并确认邻居表返回该网关的 MAC。
     */
    private static void macOSNeighborSmoke() throws Exception {
        if (isSupported()) {
            throw new IllegalStateException("macOS 原始帧能力应保持 unsupported");
        }
        if (!neighborSupported()) {
            throw new IllegalStateException("macOS 邻居表能力未加载");
        }
        String gateway = defaultIpv4Gateway();
        String trigger = "[\"" + gateway + "\"]";
        String json = neighborProbe(trigger, 1000);
        Pattern gatewayEntry = Pattern.compile("\\{\\\"ip\\\":\\\"" + Pattern.quote(gateway)
                + "\\\",\\\"mac\\\":\\\"((?:[0-9a-f]{2}:){5}[0-9a-f]{2})\\\"\\}");
        Matcher matcher = gatewayEntry.matcher(json == null ? "" : json);
        if (!matcher.find()) {
            throw new IllegalStateException("macOS 邻居表没有返回默认网关及有效 MAC: gateway="
                    + gateway + " result=" + json);
        }
        System.out.println("MACOS_NEIGHBOR_PROBE_OK gateway=" + gateway + " mac=" + matcher.group(1));
    }

    private static String defaultIpv4Gateway() throws Exception {
        Process process = new ProcessBuilder("route", "-n", "get", "-inet", "default")
                .redirectErrorStream(true)
                .start();
        if (!process.waitFor(15, TimeUnit.SECONDS)) {
            process.destroyForcibly();
            throw new IllegalStateException("查询 macOS 默认路由超时");
        }
        String output = new String(process.getInputStream().readAllBytes(),
                java.nio.charset.StandardCharsets.UTF_8);
        if (process.exitValue() != 0) {
            throw new IllegalStateException("查询 macOS 默认路由失败: " + output);
        }
        Matcher matcher = Pattern.compile("(?m)^\\s*gateway:\\s*([0-9.]+)\\s*$").matcher(output);
        if (!matcher.find()) {
            throw new IllegalStateException("默认路由没有 IPv4 gateway 字段: " + output);
        }
        return matcher.group(1);
    }

    public static void main(String[] args) throws Exception {
        if (args.length == 2 && "--macos-neighbor".equals(args[0])) {
            System.load(new File(args[1]).getAbsolutePath());
            macOSNeighborSmoke();
            return;
        }
        if (args.length != 1) {
            throw new IllegalArgumentException("usage: RustLinkBridge <path-to-native-library> "
                    + "| --macos-neighbor <path-to-librust_link.dylib>");
        }
        System.load(new File(args[0]).getAbsolutePath());
        if (!isSupported()) {
            // Windows 上原始帧不可用（需 Npcap），但邻居表可用——走邻居表冒烟
            if (!neighborSupported()) {
                throw new IllegalStateException("本平台既无原始帧也无邻居表能力");
            }
            neighborSmoke();
            return;
        }
        if (!neighborSupported()) {
            throw new IllegalStateException("邻居表能力应可用（isSupported=true 的平台也已实现）");
        }
        String version = getVersion();
        if (!"0.1.0".equals(version)) {
            throw new IllegalStateException("版本不符: " + version);
        }
        System.out.println("VERSION=" + version);

        long tx = openSocket("lo", 0x0003, false);
        long rx = openSocket("lo", 0x0003, false);
        if (tx <= 0 || rx <= 0) {
            throw new IllegalStateException("lo 打开原始 socket 失败: tx=" + tx + " rx=" + rx);
        }
        try {
            byte[] payload = String.valueOf(System.nanoTime()).getBytes(java.nio.charset.StandardCharsets.UTF_8);
            byte[] frame = ethernetFrame(0x88B5, null, payload);
            int written = sendFrame(tx, frame);
            if (written != frame.length) {
                throw new IllegalStateException("发送原始帧长度不符: " + written);
            }
            byte[] received = receiveMatching(rx, frame);
            if (received == null) {
                throw new IllegalStateException("lo 回环未收到自定义 EtherType 帧");
            }
            System.out.println("RAW_LOOPBACK_OK len=" + received.length);

            byte[] vlanPayload = ("vlan-" + System.nanoTime()).getBytes(java.nio.charset.StandardCharsets.UTF_8);
            byte[] vlanFrame = ethernetFrame(0x0800, new byte[]{0x60, 0x64}, vlanPayload);
            int vlanWritten = sendFrame(tx, vlanFrame);
            if (vlanWritten != vlanFrame.length) {
                throw new IllegalStateException("发送 VLAN 帧长度不符: " + vlanWritten);
            }
            byte[] vlanReceived = receiveMatching(rx, vlanFrame);
            if (vlanReceived == null) {
                throw new IllegalStateException("lo 回环未收到 802.1Q VLAN 帧");
            }
            System.out.println("VLAN_LOOPBACK_OK len=" + vlanReceived.length + " tpid=0x8100 tci=0x6064");

            setPromiscuous(tx, true);
            setPromiscuous(tx, false);
            System.out.println("PROMISC_TOGGLE_OK");

            byte[] timeout = receiveFrame(rx, 100);
            if (timeout != null && timeout.length > 0) {
                // 发送后的回环副本应已在上一轮被 receiveMatching 消费，这里允许极小的竞态重试
                byte[] again = receiveFrame(rx, 100);
                if (again != null && again.length > 0) {
                    throw new IllegalStateException("超时窗口仍收到意外帧: " + again.length);
                }
            }
            System.out.println("TIMEOUT_OK");
        } finally {
            closeSocket(tx);
            closeSocket(rx);
        }
        System.out.println("LINK_JNI_SMOKE_OK");
    }

    private static byte[] ethernetFrame(int etherType, byte[] vlanTagBytes, byte[] payload) {
        int header = 14 + (vlanTagBytes == null ? 0 : 4);
        byte[] frame = new byte[header + payload.length];
        for (int i = 0; i < 6; i++) {
            frame[i] = (byte) 0xff;
        }
        int offset = 12;
        if (vlanTagBytes != null) {
            frame[offset++] = (byte) 0x81;
            frame[offset++] = 0x00;
            frame[offset++] = vlanTagBytes[0];
            frame[offset++] = vlanTagBytes[1];
        }
        frame[offset++] = (byte) ((etherType >>> 8) & 0xFF);
        frame[offset++] = (byte) (etherType & 0xFF);
        System.arraycopy(payload, 0, frame, offset, payload.length);
        return frame;
    }

    private static byte[] receiveMatching(long handle, byte[] expected) throws IOException {
        for (int i = 0; i < 12; i++) {
            byte[] frame = receiveFrame(handle, 500);
            if (frame == null) {
                continue;
            }
            if (Arrays.equals(frame, expected)) {
                return frame;
            }
            System.out.println("RECV_CANDIDATE len=" + frame.length);
        }
        return null;
    }
}
