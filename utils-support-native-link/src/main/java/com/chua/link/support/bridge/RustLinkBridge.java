package com.chua.link.support.bridge;

import com.chua.common.support.utils.NativeLoader;
import com.chua.common.support.utils.NativeUtils;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import java.io.IOException;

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
     * 当前平台是否支持低成本链路层原始 socket（仅 Linux AF_PACKET 为 true）。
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
     * 接收一帧以太网帧。
     *
     * @param handle        原生句柄
     * @param timeoutMillis 超时毫秒；{@code -1} 表示无限等待，{@code 0} 表示非阻塞立即返回
     * @return 帧字节；超时返回 null
     * @throws IOException 接收失败或连接已关闭
     */
    public static native byte[] receiveFrame(long handle, int timeoutMillis) throws IOException;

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
