package com.chua.link.support;

import com.chua.common.support.network.link.LinkDevice;
import com.chua.common.support.network.link.LinkSocket;
import com.chua.common.support.network.link.LinkSocketOptions;
import com.chua.common.support.network.link.LinkSocketProvider;
import com.chua.common.support.spi.annotations.Spi;
import com.chua.link.support.bridge.RustLinkBridge;

import java.io.IOException;
import java.util.Objects;

/**
 * {@link LinkSocketProvider} 的 native 实现（Rust {@code rust_link} JNI）。
 *
 * <p>当前只有 Linux {@code AF_PACKET} 原始帧可用；Windows / macOS 的
 * {@link RustLinkBridge#isSupported()} 返回 {@code false}，因此 {@link #available()} 为
 * {@code false}，门户 {@link LinkSocket#open(LinkSocketOptions)} 会明确抛出 {@link IOException}，
 * 不伪造能力。Linux 上原生库加载成功且平台受支持时由本类打开真实原始 socket。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Spi("native")
public final class NativeLinkSocketProvider implements LinkSocketProvider {

    @Override
    public boolean available() {
        try {
            return RustLinkBridge.isLoaded() && RustLinkBridge.isSupported();
        } catch (Throwable e) {
            return false;
        }
    }

    @Override
    public LinkSocket open(LinkSocketOptions options) throws IOException {
        Objects.requireNonNull(options, "options");
        if (!RustLinkBridge.isLoaded()) {
            Throwable error = RustLinkBridge.getLoadError();
            throw new IOException("链路层原生库未加载"
                    + (error == null ? "" : ": " + rootMessage(error)));
        }
        if (!RustLinkBridge.isSupported()) {
            throw new IOException("当前平台不支持链路层原始 socket（仅 Linux AF_PACKET 可用）");
        }
        LinkDevice device = LinkDevice.find(options.deviceName());
        if (device == null) {
            throw new IOException("网卡不存在: " + options.deviceName());
        }
        long opened = RustLinkBridge.openSocket(options.deviceName(), options.etherType(),
                options.promiscuous());
        if (opened <= 0) {
            throw new IOException("打开链路层 socket 失败: " + options.deviceName());
        }
        return new NativeLinkSocket(options, device, opened);
    }

    /**
     * 取异常链最底层可读消息。
     *
     * @param error 异常
     * @return 消息
     */
    private static String rootMessage(Throwable error) {
        Throwable current = error;
        while (current.getCause() != null && current.getCause() != current) {
            current = current.getCause();
        }
        String message = current.getMessage();
        return message == null || message.isBlank() ? current.getClass().getSimpleName() : message;
    }
}
