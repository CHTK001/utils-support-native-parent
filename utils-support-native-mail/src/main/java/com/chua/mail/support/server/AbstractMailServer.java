package com.chua.mail.support.server;

import com.chua.common.support.network.ProtocolType;
import com.chua.common.support.network.server.AbstractServer;
import com.chua.common.support.network.server.ServerSetting;
import com.chua.mail.support.bridge.RustMailBridge;

import java.io.IOException;

/**
 * Rust 邮件服务器基类：把 common-starter {@link AbstractServer} 生命周期接到
 * {@link RustMailBridge} 句柄上，SMTP / POP3 / IMAP 只负责声明各自协议代码。
 *
 * <p>线协议（含监听、会话状态机、响应输出）全部在 Rust 侧；本类只做
 * 句柄的创建/启动/停止/释放与真实端口回写。邮件存取经 {@link MailEngineStore}
 * 回调落 common-starter 的 {@code Engine}。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
public abstract class AbstractMailServer extends AbstractServer {

    /**
     * 存储回调（Rust 侧与之对话并经它落 Engine）。
     */
    private volatile MailEngineStore store;

    /**
     * Rust 句柄，0 表示未创建。
     */
    private volatile long handle;

    protected AbstractMailServer(ServerSetting setting) {
        super(setting);
    }

    /**
     * 协议代码（{@link RustMailBridge#PROTOCOL_SMTP} 等）。
     *
     * @return 协议代码
     */
    protected abstract int mailProtocol();

    /**
     * 协议名（小写），用于 getProtocol/getServerUrl。
     *
     * @return 协议名
     */
    protected abstract String mailProtocolName();

    @Override
    public ProtocolType getProtocolType() {
        return ProtocolType.UNKNOWN;
    }

    @Override
    public String getProtocol() {
        return mailProtocolName();
    }

    /**
     * 原生库是否可用。
     *
     * @return true 表示可启动
     */
    protected boolean nativeAvailable() {
        return RustMailBridge.isLoaded();
    }

    /**
     * 原生库不可用的原因。
     *
     * @return 原因；可用时返回 null
     */
    protected Throwable nativeLoadError() {
        return RustMailBridge.getLoadError();
    }

    @Override
    protected void doStart() {
        try {
            if (!nativeAvailable()) {
                throw new IOException("Rust 邮件原生库 rust_mail 未加载"
                        + (nativeLoadError() != null ? "：" + nativeLoadError().getMessage() : ""));
            }
            this.store = MailEngineStore.shared();
            MailServerOptions options = MailServerOptions.shared();
            long h = RustMailBridge.open(mailProtocol(), options.toConfigJson(), store);
            this.handle = h;
            try {
                RustMailBridge.start(h, setting.getHost(), setting.getPort());
            } catch (RuntimeException | IOException e) {
                RustMailBridge.close(h);
                this.handle = 0;
                throw e;
            }
        } catch (IOException e) {
            throw new RuntimeException("邮件服务器启动失败 [" + mailProtocolName() + "]", e);
        }
    }

    @Override
    protected void doStop() {
        long h = this.handle;
        if (h != 0) {
            RustMailBridge.stop(h);
        }
    }

    @Override
    public void close() {
        try {
            stop();
        } finally {
            long h = this.handle;
            if (h != 0) {
                RustMailBridge.close(h);
                this.handle = 0;
            }
        }
    }

    @Override
    public int getPort() {
        long h = this.handle;
        if (h != 0 && RustMailBridge.isRunning(h)) {
            int actual = RustMailBridge.getPort(h);
            if (actual > 0) {
                return actual;
            }
        }
        return setting.getPort();
    }

    @Override
    public int getActiveConnections() {
        long h = this.handle;
        if (h != 0 && RustMailBridge.isRunning(h)) {
            return RustMailBridge.getActiveConnections(h);
        }
        return 0;
    }
}
