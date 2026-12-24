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
 * <p>Linux 使用 {@code AF_PACKET}，Windows 使用已安装的 Npcap，macOS 使用 BPF；
 * 动态库加载成功且平台后端可用时由本类打开真实原始 socket。缺少 Npcap/BPF、权限不足
 * 或平台后端不可用时返回 false 并由门户给出可读 IOException。</p>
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
            throw new IOException("当前平台链路层原始 socket 后端不可用（Linux 需 CAP_NET_RAW，"
                    + "Windows 需 Npcap，macOS 需 BPF 权限）");
        }
        LinkDevice device = LinkDevice.find(options.deviceName());
        if (device == null && !isExternalDeviceNameAllowed()) {
            throw new IOException("网卡不存在: " + options.deviceName());
        }
        if (device == null) {
            device = new LinkDevice(options.deviceName(), -1, null, 0,
                    false, false, false, false, false);
        }
        long opened;
        try {
            opened = RustLinkBridge.openSocket(options.deviceName(), options.etherType(),
                    options.promiscuous());
        } catch (UnsatisfiedLinkError legacyNativeArtifact) {
            throw new IOException("当前 native-link 二进制缺少所需 JNI 符号，请重建对应平台 native 资源", legacyNativeArtifact);
        }
        if (opened <= 0) {
            throw new IOException("打开链路层 socket 失败: " + options.deviceName());
        }
        return new NativeLinkSocket(options, device, opened);
    }

    /** Windows Npcap 名称是 \Device\NPF_{GUID}，macOS BPF 使用外部设备名。 */
    private static boolean isExternalDeviceNameAllowed() {
        String os = System.getProperty("os.name", "").toLowerCase(java.util.Locale.ROOT);
        return os.contains("win") || os.contains("mac") || os.contains("darwin");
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
