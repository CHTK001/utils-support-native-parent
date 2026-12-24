package com.chua.link.support.bridge;

import com.chua.common.support.utils.NativeLoader;
import com.chua.common.support.utils.NativeUtils;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import java.io.IOException;
import java.nio.ByteBuffer;

/**
 * Rust 链路层原始套接字原生桥（JNI 声明 + 库加载）。
 *
 * <p>与 {@code RustArpBridge} 同构：classpath 下 {@code native/{platform}/} 的
 * 动态库提取到临时目录后加载；加载失败只置标志位，不抛给调用方——
 * 链路层能力是可选增强，缺失时由上层按 {@link #isLoaded()} / {@link #isSupported()} 降级。</p>
 *
 * <p>句柄编码（{@code long}）：高 32 位为 Linux ifindex，低 32 位为 socket fd；
 * 关闭后 Java 侧不再复用该句柄。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
public final class RustLinkBridge {

    /**
     * 日志
     */
    private static final Logger LOG = LoggerFactory.getLogger(RustLinkBridge.class);

    /**
     * 原生库逻辑名
     */
    private static final String LIBRARY_NAME = "rust_link";

    /**
     * 是否加载成功
     */
    private static volatile boolean loaded = false;

    /**
     * 加载失败原因（诊断用）
     */
    private static volatile Throwable loadError;

    static {
        loadLibrary();
    }

    private RustLinkBridge() {
    }

    /**
     * 加载原生动态库（幂等，线程安全）。
     */
    public static synchronized void loadLibrary() {
        if (loaded) {
            return;
        }
        try {
            NativeLoader.of(LIBRARY_NAME)
                    .toTarget(NativeUtils.tempRoot().resolve("rust-link"))
                    .glob("*" + LIBRARY_NAME + "*")
                    .load();
            loaded = true;
            LOG.info("[link] native library loaded: {}", LIBRARY_NAME);
        } catch (Throwable e) {
            loadError = e;
            loaded = false;
            LOG.warn("[link] native library load failed: {}", e.getMessage());
        }
    }

    /**
     * 原生库是否已加载。
     *
     * @return true 表示已加载
     */
    public static boolean isLoaded() {
        return loaded;
    }

    /**
     * 原生库加载错误（诊断用）。
     *
     * @return 未加载成功时的异常，可能为 null
     */
    public static Throwable getLoadError() {
        return loadError;
    }

    /**
     * 当前平台是否支持链路层原始 socket（Linux AF_PACKET / Windows Npcap / macOS BPF）。
     *
     * @return true 表示可用
     */
    public static native boolean isSupported();

    /**
     * 原生库版本。
     *
     * @return 版本串；原生不可用时返回 null
     */
    public static native String getVersion();

    /**
     * 当前平台是否支持「低成本读取邻居表」。
     *
     * <p>与 {@link #isSupported()} 不同：邻居表能力在多个平台可用，
     * 而邻居表读取在 Linux（{@code /proc/net/arp}）、Windows（{@code GetIpNetTable}）
     * 与 macOS（{@code sysctl(NET_RT_FLAGS)}）都已实现。scatter 的 ARP 预过滤只依赖后者。</p>
     *
     * @return true 表示可用
     */
    public static native boolean neighborSupported();

    /**
     * 触发 ARP 解析并返回邻居表中已确认存在的主机。
     *
     * <p>实现会先对 {@code triggerJson} 中的每个地址发一个 UDP 包触发 L2 地址解析，
     * 等待 {@code waitMs} 后读取邻居表；只返回「有真实 MAC」的条目——
     * 触发过程写入的 incomplete 条目（MAC 全零）不算主机存在。</p>
     *
     * @param triggerJson 需要主动探测的地址（JSON 数组）
     * @param waitMs      触发后等待邻居表回填的毫秒数
     * @return JSON 数组 {@code [{"ip","mac"}]}；空数组表示无法判断
     */
    public static native String neighborProbe(String triggerJson, int waitMs);

    /**
     * 打开绑定到指定网卡的链路层原始 socket。
     *
     * @param interfaceName 网卡名称
     * @param protocol      以太类型（如 {@code 0x0800} 或 {@code 0x0003}=ETH_P_ALL）
     * @param promiscuous   是否开启混杂模式
     * @return 句柄（高 32 位 ifindex + 低 32 位 fd），失败抛出 IOException
     * @throws IOException 网卡不存在、无权限或系统调用失败
     */
    public static native long openSocket(String interfaceName, int protocol, boolean promiscuous)
            throws IOException;

    /**
     * 发送一帧完整以太网帧。
     *
     * @param handle 原生句柄
     * @param frame  完整 Ethernet II / VLAN 帧字节
     * @return 实际发送字节数
     * @throws IOException 发送失败或连接已关闭
     */
    public static native int sendFrame(long handle, byte[] frame) throws IOException;

    /**
     * 直接从 direct ByteBuffer 发送一段完整帧，避免 JNI byte[] 拷贝。
     *
     * @param handle 原生句柄
     * @param frame direct buffer
     * @param offset buffer 内起始偏移
     * @param length 帧长度
     * @return 实际发送字节数
     * @throws IOException 发送失败或 buffer 不是 direct buffer
     */
    public static native int sendFrameDirect(long handle, ByteBuffer frame, int offset, int length)
            throws IOException;

    /**
     * 一次 JNI 调用提交多个 direct frame；Linux 使用 sendmmsg，Windows 优先使用 Npcap
     * send queue，macOS 在一次 JNI 调用中执行多次 BPF write。offset/length 一一对应，
     * 调用方 buffer position 不变。
     *
     * @param handle 原生句柄
     * @param frames direct buffers
     * @param offsets 有效区间起点
     * @param lengths 有效区间长度
     * @return 实际接受的帧数
     * @throws IOException 发送失败或输入非法
     */
    public static native int sendBatchDirect(long handle, ByteBuffer[] frames, int[] offsets, int[] lengths)
            throws IOException;

    /**
     * 接收一帧以太网帧。
     *
     * @param handle        原生句柄
     * @param timeoutMillis 超时毫秒；{@code -1} 表示无限等待，{@code 0} 表示非阻塞立即返回
     * @return 帧字节；超时返回 null
     * @throws IOException 接收失败或连接已关闭
     */
    public static native byte[] receiveFrame(long handle, int timeoutMillis) throws IOException;

    /**
     * 直接把一帧写入 direct ByteBuffer。
     *
     * @param handle 原生句柄
     * @param frame direct buffer
     * @param offset 写入偏移
     * @param capacity 可写容量
     * @param timeoutMillis 超时毫秒
     * @return 实际帧长度，超时为 0
     * @throws IOException 接收失败或 buffer 空间不足
     */
    public static native int receiveFrameDirect(long handle, ByteBuffer frame, int offset, int capacity,
                                                 int timeoutMillis) throws IOException;

    /**
     * 批量把多帧写入同一 direct ByteBuffer；帧长度按顺序写入 lengths。
     * Linux 使用 TPACKET_V3 ring，其他平台使用各自后端的单次 JNI 批量路径。
     *
     * @param handle 原生句柄
     * @param frame 接收缓冲
     * @param offset 写入起点
     * @param capacity 可写容量
     * @param maxFrames 最多接收帧数
     * @param timeoutMillis 首帧等待超时
     * @param lengths 长度输出数组
     * @return 接收帧数
     * @throws IOException 接收失败或参数无效
     */
    public static native int receiveBatchDirect(long handle, ByteBuffer frame, int offset, int capacity,
                                                int maxFrames, int timeoutMillis, int[] lengths)
            throws IOException;

    /**
     * 动态设置混杂模式。
     *
     * @param handle  原生句柄
     * @param enabled 是否开启
     * @throws IOException 设置失败
     */
    public static native void setPromiscuous(long handle, boolean enabled) throws IOException;

    /**
     * 关闭链路层原始 socket。
     *
     * @param handle 原生句柄
     * @throws IOException 关闭失败
     */
    public static native void closeSocket(long handle) throws IOException;
}
