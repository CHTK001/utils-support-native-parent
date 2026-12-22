package com.chua.link.support;

import com.chua.common.support.network.link.LinkDevice;
import com.chua.common.support.network.link.LinkFrame;
import com.chua.common.support.network.link.LinkSocket;
import com.chua.common.support.network.link.LinkSocketOptions;
import com.chua.link.support.bridge.RustLinkBridge;

import java.io.IOException;
import java.util.Objects;
import java.util.concurrent.atomic.AtomicLong;

/**
 * {@link LinkSocket} 的 Linux {@code AF_PACKET} 原生实现（由
 * {@link NativeLinkSocketProvider} 创建）。
 *
 * <p>原生句柄高 32 位为 Linux ifindex、低 32 位为 socket fd；关闭后 Java 侧不再复用，
 * 避免跨 JNI 保存堆状态带来的并发 close use-after-free。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
final class NativeLinkSocket implements LinkSocket {

    /**
     * 打开参数
     */
    private final LinkSocketOptions options;

    /**
     * 打开的网卡
     */
    private final LinkDevice device;

    /**
     * 原生句柄；-1 表示已关闭
     */
    private final AtomicLong handle;

    /**
     * 构造原生链路层 socket（仅由 {@link NativeLinkSocketProvider#open(LinkSocketOptions)} 调用）。
     *
     * @param options 打开参数
     * @param device  网卡
     * @param handle  原生句柄
     */
    NativeLinkSocket(LinkSocketOptions options, LinkDevice device, long handle) {
        this.options = options;
        this.device = device;
        this.handle = new AtomicLong(handle);
    }

    @Override
    public LinkSocketOptions options() {
        return options;
    }

    @Override
    public LinkDevice device() {
        return device;
    }

    @Override
    public boolean isClosed() {
        return handle.get() < 0;
    }

    @Override
    public void send(LinkFrame frame) throws IOException {
        Objects.requireNonNull(frame, "frame");
        long current = requireHandle();
        byte[] raw = frame.toBytes();
        RustLinkBridge.sendFrame(current, raw);
    }

    @Override
    public LinkFrame receive(int timeoutMillis) throws IOException {
        if (timeoutMillis < 0) {
            throw new IllegalArgumentException("timeoutMillis 不能为负数: " + timeoutMillis);
        }
        long current = requireHandle();
        int nativeTimeout = timeoutMillis == 0 ? -1 : timeoutMillis;
        byte[] raw = RustLinkBridge.receiveFrame(current, nativeTimeout);
        if (raw == null) {
            return null;
        }
        try {
            return LinkFrame.parse(raw);
        } catch (IllegalArgumentException e) {
            throw new IOException("收到的链路层帧无法解析: " + e.getMessage(), e);
        }
    }

    @Override
    public void setPromiscuous(boolean enabled) throws IOException {
        long current = requireHandle();
        RustLinkBridge.setPromiscuous(current, enabled);
    }

    @Override
    public void close() throws IOException {
        long current = handle.getAndSet(-1);
        if (current >= 0) {
            RustLinkBridge.closeSocket(current);
        }
    }

    /**
     * 读取有效句柄；已关闭时抛出 IOException。
     *
     * @return 原生句柄
     * @throws IOException socket 已关闭
     */
    private long requireHandle() throws IOException {
        long current = handle.get();
        if (current < 0) {
            throw new IOException("link socket 已关闭");
        }
        return current;
    }
}
