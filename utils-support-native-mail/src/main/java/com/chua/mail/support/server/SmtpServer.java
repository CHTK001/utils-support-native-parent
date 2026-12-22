package com.chua.mail.support.server;

import com.chua.common.support.network.server.ServerSetting;
import com.chua.common.support.spi.annotations.Spi;
import com.chua.mail.support.bridge.RustMailBridge;

/**
 * SMTP 邮件收信服务器（RFC 5321 子集）。
 *
 * <p>支持 EHLO/HELO、AUTH PLAIN/LOGIN、MAIL FROM、RCPT TO、DATA（dot 透明）、
 * RSET/NOOP/QUIT/VRFY。DATA 完成后把信封与原始报文经 {@link MailEngineStore}
 * 投递到每个收件人的 INBOX（Rust 侧实现，本类只承载 Server 生命周期）。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
@Spi({"smtp", "smtp-server"})
public class SmtpServer extends AbstractMailServer {

    public SmtpServer(ServerSetting setting) {
        super(setting);
    }

    @Override
    protected int mailProtocol() {
        return RustMailBridge.PROTOCOL_SMTP;
    }

    @Override
    protected String mailProtocolName() {
        return "smtp";
    }
}
