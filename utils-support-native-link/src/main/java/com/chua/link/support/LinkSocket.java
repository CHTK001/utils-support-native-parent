package com.chua.link.support;

import com.chua.link.support.bridge.RustLinkBridge;

import java.io.IOException;
import java.util.Objects;
import java.util.concurrent.atomic.AtomicLong;

/**
 * 链路层原始帧 socket（类似 {@link java.net.DatagramSocket} 的收发接口）。
 *
 * <p>基于原生 {@code AF_PACKET} 原始套接字实现（当前仅 Linux 支持，需要
 * {@code CAP_NET_RAW} 或 root）；Windows / macOS 明确报告不支持，不静默伪装成功。</p>
 *
 * <p>用法与传统 socket 类似：</p>
 * <pre>{@code
 * LinkSocketOptions options = LinkSocketOptions.builder()
 *         .deviceName("eth0")
 *         .etherType(LinkEtherType.ARP)
 *         .promiscuous(false)
 *         .readTimeoutMillis(1000)
 *         .build();
 * try (LinkSocket socket = LinkSocket.open(options)) {
 *     socket.send(LinkAddress.BROADCAST, LinkEtherType.ARP, arpPayload);
 *     LinkFrame reply = socket.receive();
 *     if (reply != null) {
 *         System.out.println(reply);
 *     }
 * }
 * }</pre>
 *
 * <p>发送与接收线程可并发调用；{@link #close()} 幂等，并会让阻塞中的接收尽快返回失败。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
public final class LinkSocket implements AutoCloseable {

    /**
     * 打开参数
     */
    private final LinkSocketOptions options;

    /**
     * 打开的网卡（可能为 null，仅用于提供本地 MAC）
     */
    private final LinkDevice device;

    /**
     * 原生句柄；-1 表示已关闭
     */
    private final AtomicLong handle;

    /**
     * 构造链路层 socket（仅由 {@link #open(LinkSocketOptions)} 调用）。
     *
     * @param options 打开参数
     * @param device  网卡
     * @param handle  原生句柄
     */
    private LinkSocket(LinkSocketOptions options, LinkDevice device, long handle) {
        this.options = options;
        this.device = device;
        this.handle = new AtomicLong(handle);
    }

    /**
     * 当前平台是否可用链路层原始 socket。
     *
     * @return 原生库已加载且平台受支持时返回 true
     */
    public static boolean isAvailable() {
        try {
            return RustLinkBridge.isLoaded() && RustLinkBridge.isSupported();
        } catch (Throwable e) {
            return false;
        }
    }

    /**
     * 打开链路层原始 socket。
     *
     * @param options 打开参数
     * @return 已打开的 socket
     * @throws IOException 平台不支持、原生库未加载、网卡不存在、权限不足或系统调用失败
     */
    public static LinkSocket open(LinkSocketOptions options) throws IOException {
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
        return new LinkSocket(options, device, opened);
    }

    /**
     * 获取打开参数。
     *
     * @return 选项
     */
    public LinkSocketOptions options() {
        return options;
    }

    /**
     * 获取绑定的网卡描述。
     *
     * @return 网卡
     */
    public LinkDevice device() {
        return device;
    }

    /**
     * 本地 MAC 地址。
     *
     * @return 网卡 MAC；网卡没有硬件地址时返回 null
     */
    public LinkAddress localAddress() {
        return device == null ? null : device.macAddress();
    }

    /**
     * 是否已关闭。
     *
     * @return 已关闭返回 true
     */
    public boolean isClosed() {
        return handle.get() < 0;
    }

    /**
     * 发送链路层帧。
     *
     * @param frame 完整以太网帧
     * @throws IOException 发送失败或 socket 已关闭
     */
    public void send(LinkFrame frame) throws IOException {
        Objects.requireNonNull(frame, "frame");
        long current = requireHandle();
        byte[] raw = frame.toBytes();
        RustLinkBridge.sendFrame(current, raw);
    }

    /**
     * 便捷发送：自动以本机网卡 MAC 作为源地址构造并发送帧。
     *
     * @param destination 目的 MAC
     * @param etherType   EtherType
     * @param payload     载荷
     * @throws IOException 发送失败或 socket 已关闭
     */
    public void send(LinkAddress destination, int etherType, byte[] payload) throws IOException {
        Objects.requireNonNull(destination, "destination");
        LinkAddress source = localAddress();
        send(new LinkFrame(destination, source == null ? LinkAddress.ZERO : source, etherType, payload));
    }

    /**
     * 使用打开时的默认超时接收一帧。
     *
     * @return 帧；超时返回 null
     * @throws IOException 接收失败或 socket 已关闭
     */
    public LinkFrame receive() throws IOException {
        return receive(options.readTimeoutMillis());
    }

    /**
     * 接收一帧。
     *
     * @param timeoutMillis 超时毫秒；0 表示无限等待，大于 0 为超时时间
     * @return 帧；超时返回 null
     * @throws IOException 接收失败、socket 已关闭或收到的帧无法解析
     */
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

    /**
     * 动态开启或关闭混杂模式。
     *
     * @param enabled 是否开启
     * @throws IOException 设置失败或 socket 已关闭
     */
    public void setPromiscuous(boolean enabled) throws IOException {
        long current = requireHandle();
        RustLinkBridge.setPromiscuous(current, enabled);
    }

    /**
     * 关闭 socket（幂等）。
     *
     * @throws IOException 关闭原生句柄失败
     */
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
