package com.chua.mail.support;

import com.chua.common.support.network.server.Server;
import com.chua.mail.support.server.MailEngineStore;
import org.junit.jupiter.api.AfterAll;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.List;

import static com.chua.mail.support.MailWireSupport.ADMIN;
import static com.chua.mail.support.MailWireSupport.requireStatus;
import static com.chua.mail.support.MailWireSupport.smtpSend;
import static com.chua.mail.support.MailWireSupport.uniqueAccount;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

/**
 * SMTP 线协议测试：经 common {@code Server} SPI 启动真实服务器，用标准 SMTP 命令交互。
 *
 * <p>覆盖既有门户测试未覆盖的分支：未认证拒绝、HELO 单行应答、AUTH LOGIN 成功与
 * 不支持机制、命令顺序约束、dot 透明、RSET/VRFY/HELP/EXPN、非法命令、单封上限。</p>
 *
 * <p>投递结果直接读共享存储（{@link MailEngineStore#shared()}，即 Rust 回调的那一个实例）
 * 断言，避免绕经其它协议而引入无关失败面。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
class MailSmtpWireTest {

    private static Server smtp;

    @BeforeAll
    static void setup() throws IOException {
        smtp = MailWireSupport.start("smtp");
        assertTrue(smtp.getPort() > 0, "SMTP 应回写实际端口");
    }

    @AfterAll
    static void teardown() {
        MailWireSupport.closeQuiet(smtp);
    }

    @BeforeEach
    void clearMailbox() {
        MailWireSupport.clearMailbox(uniqueAccount());
    }

    private static int port() {
        return smtp.getPort();
    }

    private static String b64(String s) {
        return Base64.getEncoder().encodeToString(s.getBytes(StandardCharsets.UTF_8));
    }

    @Test
    void greetingCarriesDomainAndGreeting() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            String greeting = w.greeting();
            requireStatus(greeting, "220", "SMTP 问候");
            assertTrue(greeting.contains("localhost"), "问候应含域名，实际: " + greeting);
            assertTrue(greeting.contains("CHUA Mail Server"), "问候应含问候语，实际: " + greeting);
        }
    }

    @Test
    void ehloAdvertisesAuthAndSizeWhileHeloIsSingleLine() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            w.read();
            w.command("EHLO mail-test.local");
            List<String> ehlo = w.readMulti("250-");
            assertTrue(ehlo.size() >= 3, "EHLO 应多行应答，实际: " + ehlo);
            assertTrue(ehlo.get(0).startsWith("250-"), "EHLO 首行应为续行: " + ehlo.get(0));
            String joined = String.join("\n", ehlo);
            assertTrue(joined.contains("AUTH PLAIN LOGIN"), "EHLO 应宣告 AUTH PLAIN LOGIN");
            assertTrue(joined.contains("SIZE "), "EHLO 应宣告 SIZE");
            String last = ehlo.get(ehlo.size() - 1);
            assertFalse(last.startsWith("250-"), "EHLO 末行应为终止行: " + last);

            w.command("HELO mail-test.local");
            String helo = w.read();
            requireStatus(helo, "250", "HELO");
            assertFalse(helo.startsWith("250-"), "HELO 必须是单行应答: " + helo);
        }
    }

    @Test
    void mailCommandsBeforeAuthAreRefused() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            w.read();
            w.command("EHLO mail-test.local");
            w.readMulti("250-");
            requireStatus(w.cmd("MAIL FROM:<a@b.test>"), "530", "未认证 MAIL");
            requireStatus(w.cmd("RCPT TO:<c@localhost>"), "530", "未认证 RCPT");
            requireStatus(w.cmd("DATA"), "530", "未认证 DATA");
        }
    }

    @Test
    void rcptAndDataRequireTheirPredecessors() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            w.read();
            w.command("EHLO mail-test.local");
            w.readMulti("250-");
            requireStatus(w.cmd("AUTH PLAIN " + b64("\0admin\0admin")), "235", "AUTH");
            requireStatus(w.cmd("RCPT TO:<x@localhost>"), "503", "缺 MAIL 的 RCPT");
            requireStatus(w.cmd("DATA"), "503", "缺 MAIL/RCPT 的 DATA");
            requireStatus(w.cmd("MAIL FROM:<a@b.test>"), "250", "MAIL");
            requireStatus(w.cmd("DATA"), "503", "缺 RCPT 的 DATA");
            requireStatus(w.cmd("MAIL FROM:not-an-address"), "501", "非法 MAIL 地址");
            requireStatus(w.cmd("RCPT TO:also-bad"), "501", "非法 RCPT 地址");
        }
    }

    @Test
    void rsetClearsEnvelopeSoDataIsRefusedAgain() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            w.read();
            w.command("EHLO mail-test.local");
            w.readMulti("250-");
            requireStatus(w.cmd("AUTH PLAIN " + b64("\0admin\0admin")), "235", "AUTH");
            requireStatus(w.cmd("MAIL FROM:<a@b.test>"), "250", "MAIL");
            requireStatus(w.cmd("RCPT TO:<" + uniqueAccount() + "@localhost>"), "250", "RCPT");
            requireStatus(w.cmd("RSET"), "250", "RSET");
            requireStatus(w.cmd("DATA"), "503", "RSET 后应回到缺信封状态");
        }
    }

    @Test
    void authLoginSucceedsAndUnknownMechanismIsRefused() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            w.read();
            requireStatus(w.cmd("AUTH CRAM-MD5"), "504", "不支持的认证机制");
            requireStatus(w.cmd("AUTH LOGIN"), "334", "AUTH LOGIN 提示");
            w.sendRaw(b64(ADMIN));
            requireStatus(w.read(), "334", "AUTH LOGIN 口令提示");
            w.sendRaw(b64(ADMIN));
            requireStatus(w.read(), "235", "AUTH LOGIN 成功");
            requireStatus(w.cmd("MAIL FROM:<a@b.test>"), "250", "认证后 MAIL");
        }
    }

    @Test
    void authPlainWithoutPayloadIsChallenged() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            w.read();
            requireStatus(w.cmd("AUTH PLAIN"), "334", "无载荷 PLAIN 应发起挑战");
            w.sendRaw(b64("\0admin\0wrong"));
            requireStatus(w.read(), "535", "挑战应答密码错误");
        }
    }

    @Test
    void plainPayloadIsDecodedCaseSensitivelyWhenMechanismNameIsLowercase() throws IOException {
        // 机制名大小写不敏感，载荷大小写敏感：能解码并走到密码校验 → 535，而不是 501 解码失败
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            w.read();
            requireStatus(w.cmd("auth plain " + b64("\0" + uniqueAccount() + "\0SecretCase")),
                    "535", "小写机制名 + 大小写混合载荷应到密码校验");
            requireStatus(w.cmd("auth plain !!!not-base64!!!"), "501", "非法 base64 应回 501");
        }
    }

    @Test
    void dataDeliversOneCopyToEveryRecipient() {
        String a = uniqueAccount();
        String b = uniqueAccount();
        String subject = "Multi rcpt " + a;
        smtpSend(port(), ADMIN, ADMIN, List.of(a, b), List.of(), subject, List.of("shared body"));
        for (String rcpt : List.of(a, b)) {
            String json = MailEngineStore.shared().listMessages(rcpt, "INBOX");
            assertTrue(json.contains(subject), "收件人 " + rcpt + " 应收到主题为 " + subject + " 的邮件，实际: " + json);
            assertEquals(1, countOccurrences(json, "\"id\""), "收件人 " + rcpt + " 应恰好收到 1 封，实际: " + json);
        }
    }

    @Test
    void dataRestoresDotStuffedLines() {
        String rcpt = uniqueAccount();
        String subject = "Dot stuffing " + rcpt;
        smtpSend(port(), ADMIN, ADMIN, List.of(rcpt), List.of(),
                subject, List.of(".leading-double-dot", ".single-dot-line", "plain"));
        String raw = storedRaw(rcpt);
        assertTrue(raw.contains(subject), "原始报文应含主题，实际: " + raw);
        assertTrue(raw.contains("\r\n.leading-double-dot\r\n"), "dot-stuffing 后应还原为单点开头，实际: " + raw);
        assertTrue(raw.contains("\r\n.single-dot-line\r\n"), "单点行应原样保留，实际: " + raw);
        assertFalse(raw.contains("\r\n..leading-double-dot\r\n"), "不应保留发送端的加倍点，实际: " + raw);
        assertTrue(raw.contains("\r\nplain\r\n"), "普通行应原样保留，实际: " + raw);
    }

    @Test
    void oversizedMessageIsRejectedWith552() throws IOException {
        String rcpt = uniqueAccount();
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            w.read();
            w.command("EHLO mail-test.local");
            w.readMulti("250-");
            requireStatus(w.cmd("AUTH PLAIN " + b64("\0admin\0admin")), "235", "AUTH");
            requireStatus(w.cmd("MAIL FROM:<a@b.test>"), "250", "MAIL");
            requireStatus(w.cmd("RCPT TO:<" + rcpt + "@localhost>"), "250", "RCPT");
            requireStatus(w.cmd("DATA"), "354", "DATA");
            w.sendRaw("Subject: too big");
            w.sendRaw("");
            w.readTimeout(2);
            String chunk = "x".repeat(8192);
            boolean rejected = false;
            String reply = null;
            for (int i = 0; i < 3400 && !rejected; i++) {
                w.sendRaw(chunk);
                try {
                    reply = w.read();
                    rejected = reply.startsWith("552");
                } catch (java.net.SocketTimeoutException expected) {
                    // 尚未超限，继续发送
                }
            }
            assertTrue(rejected, "超过 25MiB 上限应回 552，最后响应: " + reply);
            String json = MailEngineStore.shared().listMessages(rcpt, "INBOX");
            assertFalse(json.contains("too big"), "超限邮件不应入库，实际: " + json);
        }
    }

    @Test
    void protocolVerbsAnswerTheirAdvertisedCodes() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(port())) {
            w.read();
            requireStatus(w.cmd("NOOP"), "250", "NOOP");
            requireStatus(w.cmd("VRFY someone"), "252", "VRFY");
            requireStatus(w.cmd("EXPN list"), "502", "EXPN");
            requireStatus(w.cmd("HELP"), "214", "HELP");
            requireStatus(w.cmd("FROBNICATE"), "500", "未知命令");
            requireStatus(w.cmd("QUIT"), "221", "QUIT");
        }
    }

    private String storedRaw(String user) {
        String json = MailEngineStore.shared().listMessages(user, "INBOX");
        assertTrue(json.contains("\"id\""), "INBOX 应有邮件: " + json);
        long id = lastId(json);
        byte[] raw = MailEngineStore.shared().getRaw(user, "INBOX", id);
        assertTrue(raw != null && raw.length > 0, "应能取回原始报文");
        return new String(raw, StandardCharsets.UTF_8);
    }

    private static long lastId(String json) {
        java.util.regex.Matcher m = java.util.regex.Pattern.compile("\"id\":(\\d+)").matcher(json);
        long last = -1L;
        while (m.find()) {
            last = Long.parseLong(m.group(1));
        }
        return last;
    }

    private static int countOccurrences(String text, String token) {
        int count = 0;
        int idx = 0;
        while ((idx = text.indexOf(token, idx)) >= 0) {
            count++;
            idx += token.length();
        }
        return count;
    }
}
