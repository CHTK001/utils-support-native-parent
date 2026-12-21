package com.chua.arp.support.bridge;

import com.chua.common.support.utils.NativeLoader;
import com.chua.common.support.utils.NativeUtils;
import lombok.extern.slf4j.Slf4j;

/**
 * Rust ARP 原生桥（JNI 声明 + 库加载）。
 *
 * <p>与 {@code RustNmapBridge} 同构：classpath 下 {@code native/{platform}/} 的
 * 动态库提取到临时目录后加载；加载失败只置标志位，不抛给调用方——
 * 预过滤是可选加速，缺失时必须能回落到纯 TCP 探活。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Slf4j
public final class RustArpBridge {

    private static final String LIBRARY_NAME = "rust_arp";

    private static volatile boolean loaded = false;
    private static volatile Throwable loadError;

    static {
        loadLibrary();
    }

    private RustArpBridge() {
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
                    .toTarget(NativeUtils.tempRoot().resolve("rust-arp"))
                    .glob("*" + LIBRARY_NAME + "*")
                    .load();
            loaded = true;
            log.info("[arp] native library loaded: {}", LIBRARY_NAME);
        } catch (Throwable e) {
            loadError = e;
            loaded = false;
            log.warn("[arp] native library load failed: {}", e.getMessage());
        }
    }

    /**
     * 原生库是否已加载。
     *
     * @return true 表示可用
     */
    public static boolean isLoaded() {
        return loaded;
    }

    /**
     * 加载错误（诊断用）。
     *
     * @return 未加载成功时的异常，可能为 null
     */
    public static Throwable getLoadError() {
        return loadError;
    }

    /**
     * 探活一批地址：返回实际有链路层回应的邻居（JSON 数组）。
     *
     * @param hostsJson   地址 JSON 数组
     * @param timeoutMs   等待预算毫秒
     * @return JSON 数组；原生不可用时返回 null
     */
    public static native String probeNeighbors(String hostsJson, int timeoutMs);

    /**
     * 当前平台是否支持低成本读取邻居表（Linux 为 true；Windows/macOS 为 false）。
     *
     * @return true 表示可以用作预过滤
     */
    public static native boolean isSupported();

    /**
     * 原生库版本。
     *
     * @return 版本串；原生不可用时返回 null
     */
    public static native String getVersion();
}
