package com.chua.mail.support.bridge;

import com.chua.common.support.utils.NativeLoader;
import com.chua.common.support.utils.NativeUtils;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import java.io.IOException;

/**
 * Rust 邮件服务器原生桥（JNI 声明 + 库加载）。
 *
 * <p>与 {@code RustLinkBridge} 同构：classpath 下 {@code native/{platform}/} 的
 * 动态库提取到临时目录后加载；加载失败只置标志位，不抛给调用方——
 * 邮件服务器能力是可选增强，缺失时由上层按 {@link #isLoaded()} / {@link #isSupported()} 降级。</p>
 *
 * <p>{@link #open(int, String, Object)} 返回 <b>服务器句柄</b>（Rust 侧注册表索引）。
 * 句柄生命周期：{@link #start(long, String, int)} 绑定端口并进入 accept 循环，
 * {@link #stop(long)} 摘流并停止，{@link #close(long)} 释放句柄与 JNI 全局引用。</p>
 *
 * <p>传输层（SMTP/POP3/IMAP 状态机）全部在 Rust 侧；邮件存储与账号校验经
 * 句柄携带的 {@code store} 对象回调回 Java（本模块用 common-starter 的 {@code Engine} 落库）。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
public final class RustMailBridge {

    /**
     * 日志
     */
    private static final Logger LOG = LoggerFactory.getLogger(RustMailBridge.class);

    /**
     * 原生库逻辑名
     */
    private static final String LIBRARY_NAME = "rust_mail";

    /**
     * 协议代码：SMTP
     */
    public static final int PROTOCOL_SMTP = 1;

    /**
     * 协议代码：POP3
     */
    public static final int PROTOCOL_POP3 = 2;

    /**
     * 协议代码：IMAP
     */
    public static final int PROTOCOL_IMAP = 3;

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

    private RustMailBridge() {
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
                    .toTarget(NativeUtils.tempRoot().resolve("rust-mail"))
                    .glob("*" + LIBRARY_NAME + "*")
                    .load();
            loaded = true;
            LOG.info("[mail] native library loaded: {}", LIBRARY_NAME);
        } catch (Throwable e) {
            loadError = e;
            loaded = false;
            LOG.warn("[mail] native library load failed: {}", e.getMessage());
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
     * 原生库是否可用（已加载）。
     *
     * @return true 表示可用
     */
    public static boolean isSupported() {
        return loaded && nativeSupported();
    }

    /**
     * 原生库版本。
     *
     * @return 版本串；原生不可用时返回 null
     */
    public static String getVersion() {
        return loaded ? nativeVersion() : null;
    }

    /**
     * 创建一个协议服务器运行时。
     *
     * @param protocol   协议代码（{@link #PROTOCOL_SMTP} / {@link #PROTOCOL_POP3} / {@link #PROTOCOL_IMAP}）
     * @param configJson 配置 JSON（domain / greeting / timeoutSecs / maxMessageSize）
     * @param store      存储回调对象（本机 {@link com.chua.mail.support.server.MailEngineStore}）；
     *                   句柄存续期间 Rust 侧持有其 JNI 全局引用
     * @return 服务器句柄
     * @throws java.io.IOException 原生不可用或参数非法
     */
    public static native long open(int protocol, String configJson, Object store) throws IOException;

    /**
     * 绑定端口并启动监听。
     *
     * @param handle 服务器句柄
     * @param host   监听地址（如 0.0.0.0 / 127.0.0.1）
     * @param port   监听端口；0 = 随机可用端口
     * @throws java.io.IOException 绑定失败或句柄无效
     */
    public static native void start(long handle, String host, int port) throws IOException;

    /**
     * 停止监听并摘流（已建立连接继续服务完存量后关闭）。
     *
     * @param handle 服务器句柄
     */
    public static native void stop(long handle);

    /**
     * 句柄对应的服务器是否正在监听。
     *
     * @param handle 服务器句柄
     * @return true 表示运行中
     */
    public static native boolean isRunning(long handle);

    /**
     * 句柄对应的服务器实际监听端口。
     *
     * @param handle 服务器句柄
     * @return 端口号；未启动或句柄无效返回 -1
     */
    public static native int getPort(long handle);

    /**
     * 句柄对应的服务器活跃连接数。
     *
     * @param handle 服务器句柄
     * @return 活跃 TCP 连接数
     */
    public static native int getActiveConnections(long handle);

    /**
     * 关闭句柄：若仍在运行先停止，再释放句柄与存储回调的 JNI 全局引用。
     *
     * @param handle 服务器句柄
     */
    public static native void close(long handle);

    private static native boolean nativeSupported();

    private static native String nativeVersion();
}
