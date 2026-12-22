package com.chua.mail.support.server;

import com.chua.common.support.network.server.ServerSetting;
import com.chua.common.support.spi.annotations.Spi;
import com.chua.mail.support.bridge.RustMailBridge;

/**
 * POP3 邮件取信服务器（RFC 1939）。
 *
 * <p>支持 USER/PASS、STAT、LIST、UIDL、RETR、TOP、DELE、RSET、NOOP、QUIT
 * （删除在 QUIT 时提交，RSET 撤销）。POP3 固定读取 INBOX。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
@Spi({"pop3", "pop3-server"})
public class Pop3Server extends AbstractMailServer {

    public Pop3Server(ServerSetting setting) {
        super(setting);
    }

    @Override
    protected int mailProtocol() {
        return RustMailBridge.PROTOCOL_POP3;
    }

    @Override
    protected String mailProtocolName() {
        return "pop3";
    }
}
