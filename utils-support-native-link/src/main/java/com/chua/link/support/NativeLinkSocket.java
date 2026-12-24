package com.chua.link.support;

import com.chua.common.support.network.link.LinkDevice;
import com.chua.common.support.network.link.LinkFrame;
import com.chua.common.support.network.link.LinkSocket;
import com.chua.common.support.network.link.LinkSocketOptions;
import com.chua.link.support.bridge.RustLinkBridge;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.util.Objects;
import java.util.concurrent.atomic.AtomicLong;

/**
 * {@link LinkSocket} 的平台原生实现（Linux {@code AF_PACKET}、Windows Npcap、
 * macOS BPF，由 {@link NativeLinkSocketProvider} 创建）。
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
    public void sendRaw(byte[] frame) throws IOException {
        Objects.requireNonNull(frame, "frame");
        RustLinkBridge.sendFrame(requireHandle(), frame);
    }

    @Override
    public void send(ByteBuffer frame) throws IOException {
        Objects.requireNonNull(frame, "frame");
        if (!frame.isDirect()) {
            LinkSocket.super.send(frame);
            return;
        }
        int position = frame.position();
        int length = frame.remaining();
        try {
            RustLinkBridge.sendFrameDirect(requireHandle(), frame, position, length);
        } catch (UnsatisfiedLinkError olderNativeArtifact) {
            ByteBuffer view = frame.duplicate();
            byte[] raw = new byte[length];
            view.get(raw);
            sendRaw(raw);
        }
    }

    @Override
    public int sendBatch(ByteBuffer[] frames) throws IOException {
        Objects.requireNonNull(frames, "frames");
        int[] offsets = new int[frames.length];
        int[] lengths = new int[frames.length];
        for (int i = 0; i < frames.length; i++) {
            ByteBuffer frame = Objects.requireNonNull(frames[i], "frames[" + i + "]");
            if (!frame.isDirect()) {
                return LinkSocket.super.sendBatch(frames);
            }
            offsets[i] = frame.position();
            lengths[i] = frame.remaining();
        }
        try {
            return RustLinkBridge.sendBatchDirect(requireHandle(), frames, offsets, lengths);
        } catch (UnsatisfiedLinkError olderNativeArtifact) {
            return LinkSocket.super.sendBatch(frames);
        }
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
    public int receive(ByteBuffer target, int timeoutMillis) throws IOException {
        Objects.requireNonNull(target, "target");
        if (!target.isDirect()) {
            return LinkSocket.super.receive(target, timeoutMillis);
        }
        int position = target.position();
        int nativeTimeout = timeoutMillis == 0 ? -1 : timeoutMillis;
        int received;
        try {
            received = RustLinkBridge.receiveFrameDirect(requireHandle(), target, position, target.remaining(), nativeTimeout);
        } catch (UnsatisfiedLinkError olderNativeArtifact) {
            return LinkSocket.super.receive(target, timeoutMillis);
        }
        if (received > 0) {
            target.position(position + received);
        }
        return received;
    }

    @Override
    public int receiveBatch(ByteBuffer target, int[] lengths, int timeoutMillis) throws IOException {
        Objects.requireNonNull(target, "target");
        Objects.requireNonNull(lengths, "lengths");
        if (!target.isDirect()) {
            return LinkSocket.super.receiveBatch(target, lengths, timeoutMillis);
        }
        if (timeoutMillis < 0) {
            throw new IllegalArgumentException("timeoutMillis 不能为负数: " + timeoutMillis);
        }
        int position = target.position();
        int count;
        try {
            count = RustLinkBridge.receiveBatchDirect(requireHandle(), target, position, target.remaining(),
                    lengths.length, timeoutMillis == 0 ? -1 : timeoutMillis, lengths);
        } catch (UnsatisfiedLinkError olderNativeArtifact) {
            int received = 0;
            for (int index = 0; index < lengths.length; index++) {
                int length = receive(target, index == 0 ? timeoutMillis : 1);
                if (length <= 0) {
                    break;
                }
                lengths[received++] = length;
            }
            return received;
        }
        if (count < 0 || count > lengths.length) {
            throw new IOException("native receiveBatch 返回帧数无效: " + count);
        }
        int total = 0;
        for (int i = 0; i < count; i++) {
            if (lengths[i] < LinkFrame.HEADER_LENGTH) {
                throw new IOException("native receiveBatch 返回无效帧长度: " + lengths[i]);
            }
            total = Math.addExact(total, lengths[i]);
        }
        if (total > target.remaining()) {
            throw new IOException("native receiveBatch 返回字节数超过目标缓冲区容量");
        }
        if (total > 0) {
            target.position(position + total);
        }
        return count;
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
