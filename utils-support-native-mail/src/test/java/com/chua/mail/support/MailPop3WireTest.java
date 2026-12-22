package com.chua.mail.support;

import com.chua.common.support.network.server.Server;
import com.chua.mail.support.server.MailEngineStore;
import org.junit.jupiter.api.AfterAll;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.List;

import static com.chua.mail.support.MailWireSupport.requireStatus;
import static com.chua.mail.support.MailWireSupport.smtpSend;
import static com.chua.mail.support.MailWireSupport.uniqueAccount;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

/**
 * POP3 线协议测试（RFC 1939 子集）：USER/PASS、STAT/LIST/UIDL、RETR/TOP、DELE/RSET、
 * CAPA、NOOP、错误路径，以及「QUIT 才提交删除」这一事务语义。
 *
 * @author CH
 * @since 4.0.0.43
 */
class MailPop3WireTest {

    private static Server smtp;
    private static Server pop3;

    @BeforeAll
    static void setup() throws IOException {
        smtp = MailWireSupport.start("smtp");
        pop3 = MailWireSupport.start("pop3");
        assertTrue(pop3.getPort() > 0, "POP3 应回写实际端口");
    }

    @AfterAll
    static void teardown() {
        MailWireSupport.closeQuiet(smtp);
        MailWireSupport.closeQuiet(pop3);
    }

    @BeforeEach
    void clearMailbox() {
        MailWireSupport.clearMailbox(uniqueAccount());
    }

    private static int pop3Port() {
        return pop3.getPort();
    }

    /**
     * 建连并完成 USER/PASS。
     *
     * @param user 账号（同时作为口令）
     * @return 已认证连接
     */
    private static MailWireSupport.Wire login(String user) throws IOException {
        MailWireSupport.Wire w = new MailWireSupport.Wire(pop3Port());
        requireStatus(w.greeting(), "+OK", "POP3 问候");
        requireStatus(w.cmd("USER " + user), "+OK", "USER");
        requireStatus(w.cmd("PASS " + user), "+OK", "PASS");
        return w;
    }

    private static String mailUser() {
        String user = uniqueAccount();
        smtpSend(smtp.getPort(), user, "Subject for " + user, "body line one");
        return user;
    }

    private static String mailUser(String subject, List<String> body) {
        String user = uniqueAccount();
        smtpSend(smtp.getPort(), user, subject, body);
        return user;
    }

    @Test
    void greetingAndCapaAdvertiseCapabilities() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(pop3Port())) {
            String greeting = w.greeting();
            requireStatus(greeting, "+OK", "POP3 问候");
            assertTrue(greeting.contains("localhost"), "问候应含域名: " + greeting);
            requireStatus(w.cmd("CAPA"), "+OK", "CAPA");
            List<String> caps = w.readUntilDot();
            assertTrue(caps.contains("TOP"), "CAPA 应含 TOP: " + caps);
            assertTrue(caps.contains("UIDL"), "CAPA 应含 UIDL: " + caps);
            assertTrue(caps.contains("USER"), "CAPA 应含 USER: " + caps);
        }
    }

    @Test
    void commandsBeforeLoginAreRefused() throws IOException {
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(pop3Port())) {
            w.read();
            requireStatus(w.cmd("STAT"), "-ERR", "未登录 STAT");
            requireStatus(w.cmd("LIST"), "-ERR", "未登录 LIST");
            requireStatus(w.cmd("RETR 1"), "-ERR", "未登录 RETR");
            requireStatus(w.cmd("PASS pw"), "-ERR", "未 USER 的 PASS");
            requireStatus(w.cmd("USER nobody"), "+OK", "USER 只记名");
            requireStatus(w.cmd("PASS wrong"), "-ERR", "错误口令");
        }
    }

    @Test
    void wrongPasswordIsRejected() throws IOException {
        String user = mailUser();
        try (MailWireSupport.Wire w = new MailWireSupport.Wire(pop3Port())) {
            w.read();
            requireStatus(w.cmd("USER " + user), "+OK", "USER");
            requireStatus(w.cmd("PASS not-the-password"), "-ERR", "错误口令应被拒");
            // 认证失败后仍可重试
            requireStatus(w.cmd("PASS " + user), "+OK", "重试正确口令应成功");
        }
    }

    @Test
    void statListAndUidlReflectDeliveredMail() throws IOException {
        String user = mailUser();
        try (MailWireSupport.Wire w = login(user)) {
            String stat = w.cmd("STAT");
            requireStatus(stat, "+OK 1 ", "STAT 应报 1 封");
            String[] parts = stat.split("\\s+");
            long size = Long.parseLong(parts[2]);
            assertTrue(size > 0, "STAT 应报正的总字节数: " + stat);

            requireStatus(w.cmd("LIST"), "+OK 1 ", "LIST 首行");
            String entry = w.read();
            assertTrue(entry.startsWith("1 "), "LIST 应列出 1 号邮件: " + entry);
            assertEquals(Long.toString(size), entry.split("\\s+")[1], "LIST 尺寸应与 STAT 一致");
            assertEquals(".", w.read(), "LIST 应以 . 结束");

            requireStatus(w.cmd("LIST 1"), "+OK 1 ", "LIST 单条");
            requireStatus(w.cmd("LIST 2"), "-ERR", "越界编号应被拒");

            requireStatus(w.cmd("UIDL"), "+OK 1 ", "UIDL 首行");
            String uidl = w.read();
            assertTrue(uidl.startsWith("1 "), "UIDL 应列出 1 号邮件: " + uidl);
            assertEquals(".", w.read(), "UIDL 应以 . 结束");
            requireStatus(w.cmd("UIDL 1"), "+OK 1 ", "UIDL 单条");
            requireStatus(w.cmd("UIDL 2"), "-ERR", "越界 UIDL 应被拒");
        }
    }

    @Test
    void retrReturnsRawMessageAndDotStuffsBody() throws IOException {
        String user = uniqueAccount();
        String subject = "Retr " + user;
        smtpSend(smtp.getPort(), user, subject, List.of(".starts-with-dot", "normal"));
        try (MailWireSupport.Wire w = login(user)) {
            String head = w.cmd("RETR 1");
            requireStatus(head, "+OK", "RETR");
            List<String> lines = w.readUntilDot();
            String content = String.join("\n", lines);
            assertTrue(content.contains(subject), "RETR 应含主题: " + content);
            assertTrue(content.contains(".starts-with-dot"), "检索行首点应保留: " + content);
            requireStatus(w.cmd("RETR 2"), "-ERR", "越界 RETR");
            requireStatus(w.cmd("RETR abc"), "-ERR", "非数字 RETR");
        }
    }

    @Test
    void topReturnsHeadersAndLimitedBodyLines() throws IOException {
        String user = uniqueAccount();
        String subject = "Top " + user;
        smtpSend(smtp.getPort(), user, subject, List.of("body-one", "body-two", "body-three"));
        try (MailWireSupport.Wire w = login(user)) {
            requireStatus(w.cmd("TOP 1 1"), "+OK", "TOP");
            List<String> lines = w.readUntilDot();
            String joined = String.join("\n", lines);
            assertTrue(joined.contains(subject), "TOP 应含头: " + joined);
            long bodyLines = lines.stream().filter(l -> l.startsWith("body-")).count();
            assertEquals(1L, bodyLines, "TOP 1 应只回 1 行正文，实际: " + joined);

            requireStatus(w.cmd("TOP 1 0"), "+OK", "TOP 0 行");
            List<String> headOnly = w.readUntilDot();
            assertTrue(headOnly.stream().noneMatch(l -> l.startsWith("body-")), "TOP 0 不应含正文: " + headOnly);
            requireStatus(w.cmd("TOP 1"), "-ERR", "缺行数参数应被拒");
            requireStatus(w.cmd("TOP 9 0"), "-ERR", "越界编号应被拒");
        }
    }

    @Test
    void deleteIsCommittedOnlyOnQuitAndRsetUndoesIt() throws IOException {
        String user = mailUser();
        try (MailWireSupport.Wire w = login(user)) {
            requireStatus(w.cmd("DELE 1"), "+OK", "DELE");
            requireStatus(w.cmd("DELE 1"), "-ERR", "重复 DELE 应被拒");
            requireStatus(w.cmd("STAT"), "+OK 0 ", "DELE 后 STAT 应报 0 封");
            requireStatus(w.cmd("RETR 1"), "-ERR", "DELE 后不可 RETR");
            requireStatus(w.cmd("RSET"), "+OK", "RSET");
            requireStatus(w.cmd("STAT"), "+OK 1 ", "RSET 后应恢复 1 封");
            requireStatus(w.cmd("DELE 1"), "+OK", "再次 DELE");
            requireStatus(w.cmd("QUIT"), "+OK", "QUIT");
        }
        // QUIT 已提交删除：重连应为 0 封
        try (MailWireSupport.Wire w = login(user)) {
            requireStatus(w.cmd("STAT"), "+OK 0 ", "QUIT 后应提交删除");
        }
        assertFalse(MailEngineStore.shared().listMessages(user, "INBOX").contains("\"id\""),
                "存储层也应删除该邮件");
    }

    @Test
    void abruptDisconnectRollsBackPendingDeletes() throws IOException {
        String user = mailUser();
        try (MailWireSupport.Wire w = login(user)) {
            requireStatus(w.cmd("DELE 1"), "+OK", "DELE");
            // 不发 QUIT 直接断开：事务未提交
        }
        try (MailWireSupport.Wire w = login(user)) {
            requireStatus(w.cmd("STAT"), "+OK 1 ", "未 QUIT 的删除不应生效");
        }
    }

    @Test
    void noopAndUnknownCommandBehaveAsSpecified() throws IOException {
        String user = mailUser();
        try (MailWireSupport.Wire w = login(user)) {
            requireStatus(w.cmd("NOOP"), "+OK", "NOOP");
            requireStatus(w.cmd("BOGUS"), "-ERR", "未知命令");
            requireStatus(w.cmd("QUIT"), "+OK", "QUIT");
        }
    }

    @Test
    void uidlIsStableAcrossSessions() throws IOException {
        String user = mailUser();
        String first;
        try (MailWireSupport.Wire w = login(user)) {
            String response = w.cmd("UIDL 1");
            requireStatus(response, "+OK", "UIDL");
            first = response.split("\\s+")[2];
        }
        try (MailWireSupport.Wire w = login(user)) {
            String response = w.cmd("UIDL 1");
            requireStatus(response, "+OK", "UIDL 重连");
            String again = response.split("\\s+")[2];
            assertEquals(first, again, "同一封邮件的 UID 应跨会话稳定");
            assertNotEquals("", again, "UID 不应为空");
        }
    }
}
