package com.chua.link.support.bridge;

import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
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

    static native int sendFrameDirect(long handle, ByteBuffer frame, int offset, int length) throws IOException;

    static native int sendBatchDirect(long handle, ByteBuffer[] frames, int[] offsets, int[] lengths)
            throws IOException;

    static native byte[] receiveFrame(long handle, int timeoutMillis) throws IOException;

    static native int receiveFrameDirect(long handle, ByteBuffer frame, int offset, int capacity,
                                         int timeoutMillis) throws IOException;

    static native int receiveBatchDirect(long handle, ByteBuffer frame, int offset, int capacity,
                                         int maxFrames, int timeoutMillis, int[] lengths) throws IOException;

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
        if (args.length == 2 && "--neighbor".equals(args[0])) {
            System.load(new File(args[1]).getAbsolutePath());
            neighborSmoke();
            return;
        }
        if (args.length >= 4 && "--pps".equals(args[0])) {
            System.load(new File(args[1]).getAbsolutePath());
            ppsSmoke(args[2], Integer.parseInt(args[3]), args.length >= 5 ? Integer.parseInt(args[4]) : 32);
            return;
        }
        if (args.length == 3 && "--raw".equals(args[0])) {
            System.load(new File(args[1]).getAbsolutePath());
            rawSmoke(args[2]);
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

        rawSmoke("lo");
    }

    private static void rawSmoke(String interfaceName) throws Exception {
        if (!isSupported()) {
            throw new IllegalStateException("当前平台 raw-frame 后端不可用");
        }
        long tx = 0;
        long rx = 0;
        long quietRx = 0;
        try {
            tx = openSocket(interfaceName, 0x0003, false);
            rx = openSocket(interfaceName, 0x0003, false);
            // Use an EtherType with no producer for the final timeout assertion.
            // ETH_P_ALL also sees unrelated runner background traffic on lo.
            quietRx = openSocket(interfaceName, 0x88B8, false);
            if (tx <= 0 || rx <= 0 || quietRx <= 0) {
                throw new IllegalStateException(interfaceName + " 打开原始 socket 失败: tx=" + tx
                        + " rx=" + rx + " quietRx=" + quietRx);
            }
            byte[] payload = String.valueOf(System.nanoTime()).getBytes(java.nio.charset.StandardCharsets.UTF_8);
            byte[] frame = ethernetFrame(0x88B5, null, payload);
            System.out.println("RAW_STAGE send");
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
            System.out.println("RAW_STAGE vlan-send");
            int vlanWritten = sendFrame(tx, vlanFrame);
            if (vlanWritten != vlanFrame.length) {
                throw new IllegalStateException("发送 VLAN 帧长度不符: " + vlanWritten);
            }
            byte[] vlanReceived = receiveMatching(rx, vlanFrame);
            if (vlanReceived == null) {
                throw new IllegalStateException("lo 回环未收到 802.1Q VLAN 帧");
            }
            System.out.println("VLAN_LOOPBACK_OK len=" + vlanReceived.length + " tpid=0x8100 tci=0x6064");

            batchLoopback(tx, interfaceName);

            try {
                setPromiscuous(tx, true);
                setPromiscuous(tx, false);
                System.out.println("PROMISC_TOGGLE_OK");
            } catch (IOException reopenRequired) {
                if (!reopenRequired.getMessage().contains("重新打开")) {
                    throw reopenRequired;
                }
                System.out.println("PROMISC_REOPEN_REQUIRED");
            }

            int drained = drainLoopbackQueue(quietRx, 500);
            if (drained > 0) {
                System.out.println("DRAINED_LOOPBACK_FRAMES count=" + drained);
            }
            byte[] timeout = receiveFrame(quietRx, 100);
            if (timeout != null && timeout.length > 0) {
                throw new IllegalStateException("排空回环队列后仍收到意外帧: " + timeout.length);
            }
            System.out.println("TIMEOUT_OK");
        } finally {
            if (tx > 0) {
                closeSocket(tx);
            }
            if (rx > 0) {
                closeSocket(rx);
            }
            if (quietRx > 0) {
                closeSocket(quietRx);
            }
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

    private static int drainLoopbackQueue(long handle, long drainMillis) throws IOException {
        long deadline = System.nanoTime() + drainMillis * 1_000_000L;
        int drained = 0;
        while (System.nanoTime() < deadline) {
            byte[] frame = receiveFrame(handle, 25);
            if (frame != null && frame.length > 0) {
                drained++;
            }
        }
        return drained;
    }

    private static void batchLoopback(long tx, String interfaceName) throws IOException {
        long rx = openSocket(interfaceName, 0x88B6, false);
        if (rx <= 0) {
            throw new IllegalStateException("batch receive socket 打开失败");
        }
        try {
            byte[] first = ethernetFrame(0x88B6, null,
                    ("batch-a-" + System.nanoTime()).getBytes(java.nio.charset.StandardCharsets.UTF_8));
            byte[] second = ethernetFrame(0x88B6, null,
                    ("batch-b-" + System.nanoTime()).getBytes(java.nio.charset.StandardCharsets.UTF_8));
            ByteBuffer firstBuffer = direct(first);
            ByteBuffer secondBuffer = direct(second);
            int sent = sendBatchDirect(tx, new ByteBuffer[]{firstBuffer, secondBuffer},
                    new int[]{0, 0}, new int[]{first.length, second.length});
            if (sent != 2) {
                throw new IllegalStateException("batch send 数量不符: " + sent);
            }
            ByteBuffer received = ByteBuffer.allocateDirect(65536);
            int[] lengths = new int[2];
            int count = receiveBatchDirect(rx, received, 0, received.capacity(), 2, 1000, lengths);
            if (count != 2 || lengths[0] != first.length || lengths[1] != second.length) {
                throw new IllegalStateException("batch receive 数量/长度不符: count=" + count
                        + " lengths=" + Arrays.toString(lengths));
            }
            byte[] actualFirst = readDirect(received, 0, lengths[0]);
            byte[] actualSecond = readDirect(received, lengths[0], lengths[1]);
            if (!Arrays.equals(first, actualFirst) || !Arrays.equals(second, actualSecond)) {
                throw new IllegalStateException("batch receive 帧内容不一致");
            }
            System.out.println("BATCH_LOOPBACK_OK frames=2");
        } finally {
            closeSocket(rx);
        }
    }

    private static void ppsSmoke(String interfaceName, int seconds, int batchSize) throws Exception {
        if (!isSupported()) {
            System.out.println("PPS_SKIPPED native raw-frame backend unavailable");
            return;
        }
        if (seconds <= 0 || batchSize <= 0) {
            throw new IllegalArgumentException("seconds 和 batchSize 必须大于 0");
        }
        long tx = openSocket(interfaceName, 0x0003, false);
        if (tx <= 0) {
            throw new IllegalStateException("PPS socket 打开失败: " + interfaceName);
        }
        try {
            byte[] raw = ethernetFrame(0x88B7, null, "pps".getBytes(java.nio.charset.StandardCharsets.UTF_8));
            ByteBuffer single = direct(raw);
            ByteBuffer[] batch = new ByteBuffer[batchSize];
            int[] offsets = new int[batchSize];
            int[] lengths = new int[batchSize];
            for (int i = 0; i < batchSize; i++) {
                batch[i] = direct(raw);
                lengths[i] = raw.length;
            }
            runPpsWarmup(tx, single, batch, offsets, lengths, batchSize);
            long[] singles = new long[4];
            long[] batches = new long[4];
            for (int round = 0; round < 4; round++) {
                if ((round & 1) == 0) {
                    singles[round] = measureSingle(tx, single, seconds);
                    batches[round] = measureBatch(tx, batch, offsets, lengths, seconds);
                } else {
                    batches[round] = measureBatch(tx, batch, offsets, lengths, seconds);
                    singles[round] = measureSingle(tx, single, seconds);
                }
            }
            double singleMedian = medianPps(singles, seconds);
            double batchMedian = medianPps(batches, seconds);
            System.out.println("PPS_ABBA_SINGLE samples=" + java.util.Arrays.toString(singles)
                    + " secondsPerSample=" + seconds + " medianPps=" + singleMedian);
            System.out.println("PPS_ABBA_BATCH samples=" + java.util.Arrays.toString(batches)
                    + " batch=" + batchSize + " secondsPerSample=" + seconds + " medianPps=" + batchMedian);
            System.out.println("PPS_ABBA_RATIO batchOverSingle=" + (batchMedian / singleMedian));
        } finally {
            closeSocket(tx);
        }
    }

    private static void runPpsWarmup(long handle, ByteBuffer single, ByteBuffer[] batch,
                                     int[] offsets, int[] lengths, int batchSize) throws IOException {
        long deadline = System.nanoTime() + 500_000_000L;
        while (System.nanoTime() < deadline) {
            sendFrameDirect(handle, single, 0, single.remaining());
            sendBatchDirect(handle, batch, offsets, lengths);
        }
    }

    private static long measureSingle(long handle, ByteBuffer frame, int seconds) throws IOException {
        long deadline = System.nanoTime() + seconds * 1_000_000_000L;
        long frames = 0;
        while (System.nanoTime() < deadline) {
            int sent = sendFrameDirect(handle, frame, 0, frame.remaining());
            if (sent <= 0) {
                break;
            }
            frames++;
        }
        return frames;
    }

    private static long measureBatch(long handle, ByteBuffer[] frames, int[] offsets,
                                     int[] lengths, int seconds) throws IOException {
        long deadline = System.nanoTime() + seconds * 1_000_000_000L;
        long sentFrames = 0;
        while (System.nanoTime() < deadline) {
            int sent = sendBatchDirect(handle, frames, offsets, lengths);
            if (sent <= 0) {
                break;
            }
            sentFrames += sent;
        }
        return sentFrames;
    }

    private static double medianPps(long[] samples, int seconds) {
        double[] pps = new double[samples.length];
        for (int i = 0; i < samples.length; i++) {
            pps[i] = samples[i] / (double) seconds;
        }
        Arrays.sort(pps);
        return (pps[1] + pps[2]) / 2.0;
    }

    private static ByteBuffer direct(byte[] bytes) {
        ByteBuffer buffer = ByteBuffer.allocateDirect(bytes.length);
        buffer.put(bytes).flip();
        return buffer;
    }

    private static byte[] readDirect(ByteBuffer buffer, int offset, int length) {
        ByteBuffer view = buffer.duplicate();
        view.position(offset).limit(offset + length);
        byte[] bytes = new byte[length];
        view.get(bytes);
        return bytes;
    }
}
