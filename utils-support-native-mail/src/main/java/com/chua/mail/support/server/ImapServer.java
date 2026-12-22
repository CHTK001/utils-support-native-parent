package com.chua.mail.support.server;

import com.chua.common.support.network.server.ServerSetting;
import com.chua.common.support.spi.annotations.Spi;
import com.chua.mail.support.bridge.RustMailBridge;

/**
 * IMAP4rev1 邮件服务器（RFC 3501 子集）。
 *
 * <p>支持 LOGIN、CAPABILITY、SELECT/EXAMINE、CREATE/DELETE/RENAME、LIST/LSUB、
 * STATUS、FETCH（FLAGS/ENVELOPE/INTERNALDATE/RFC822.SIZE/RFC822/BODY[]/BODYSTRUCTURE 简化）、
 * STORE、COPY、SEARCH（常用子集）、APPEND、EXPUNGE、CLOSE、NOOP、LOGOUT、UID 命令。
 * 邮件与文件夹经 {@link MailEngineStore} 落 Engine。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
@Spi({"imap", "imap-server"})
public class ImapServer extends AbstractMailServer {

    public ImapServer(ServerSetting setting) {
        super(setting);
    }

    @Override
    protected int mailProtocol() {
        return RustMailBridge.PROTOCOL_IMAP;
    }

    @Override
    protected String mailProtocolName() {
        return "imap";
    }
}
