package com.chua.mail.support;

import com.chua.common.support.network.server.Server;
import com.chua.common.support.network.server.ServerSetting;
import com.chua.common.support.spi.ServiceProvider;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Base64;
import java.util.List;

import org.junit.jupiter.api.AfterAll;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

/**
 * 邮件服务器门户测试：经 common-starter 的 {@link Server} SPI 入口真实启动
 * SMTP / POP3 / IMAP 三个原生服务器并用标准线协议收发，断言业务结论。
 *
 * <p>门户 = {@code Server} SPI（调用方真正使用的入口，{@code Server.builder().type("smtp")...}）。
 * 三个协议共享同一存储（{@code MailEngineStore.shared()}，默认 memory Engine），
 * 因此 SMTP 投递后 POP3 / IMAP 都能读到同一封邮件——这是本测试的核心断言。</p>
 *
 * <p>每个用例投递到各自独立账号（{@code mail.server.users} 配置多个账号），
 * 用例之间互不依赖、执行顺序无关。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
class MailServerPortalTest {

    private static Server smtp;
    private static Server pop3;
    private static Server imap;
    private static int smtpPort;
    private static int pop3Port;
    private static int imapPort;

    @BeforeAll
    static void setup() throws Exception {
        // 多个独立账号：每个用例一个收件箱，互不干扰（内存引擎进程级共享，需按账号隔离）
        System.setProperty("mail.server.users",
                "[{\"name\":\"admin\",\"password\":\"admin\"},"
                        + "{\"name\":\"boxa\",\"password\":\"pa\"},"
                        + "{\"name\":\"boxb\",\"password\":\"pb\"},"
                        + "{\"name\":\"boxc\",\"password\":\"pc\"}]");
        smtp = Server.builder().type("smtp").host("127.0.0.1").port(0).build();
        pop3 = Server.builder().type("pop3").host("127.0.0.1").port(0).build();
        imap = Server.builder().type("imap").host("127.0.0.1").port(0).build();
        smtp.start();
        pop3.start();
        imap.start();
        smtpPort = smtp.getPort();
        pop3Port = pop3.getPort();
        imapPort = imap.getPort();
        assertTrue(smtpPort > 0, "SMTP 应回写实际监听端口");
        assertTrue(pop3Port > 0, "POP3 应回写实际监听端口");
        assertTrue(imapPort > 0, "IMAP 应回写实际监听端口");
    }

    @AfterAll
    static void teardown() {
        closeQuiet(smtp);
        closeQuiet(pop3);
        closeQuiet(imap);
    }

    private static void closeQuiet(Server server) {
        if (server != null) {
            try {
                server.stop();
            } catch (Throwable ignored) {
                // 关闭清理失败不阻断其它断言
            }
        }
    }

    @Test
    void spiRegistersThreeProtocols() {
        ServiceProvider<Server> provider = ServiceProvider.of(Server.class);
        assertNotNull(provider.getNewExtension("smtp", new ServerSetting()), "smtp 应可经 SPI 实例化");
        assertNotNull(provider.getNewExtension("pop3", new ServerSetting()), "pop3 应可经 SPI 实例化");
        assertNotNull(provider.getNewExtension("imap", new ServerSetting()), "imap 应可经 SPI 实例化");
    }

    @Test
    void smtpAuthRejectsWrongPassword() throws IOException {
        try (Wire s = new Wire(smtpPort)) {
            assertEquals("220", s.greeting().substring(0, 3));
            s.command("EHLO portal.test");
            s.readUntilContinuationEnds();
            s.command("AUTH LOGIN");
            assertEquals("334", s.read().substring(0, 3));
            s.sendRaw(Base64.getEncoder().encodeToString("admin".getBytes(StandardCharsets.UTF_8)));
            assertEquals("334", s.read().substring(0, 3));
            s.sendRaw(Base64.getEncoder().encodeToString("wrong-password".getBytes(StandardCharsets.UTF_8)));
            String line = s.read();
            assertTrue(line.startsWith("535"), "错误密码应被拒，实际: " + line);
        }
    }

    @Test
    void smtpDeliversThenPop3ReadsSameMailbox() throws IOException {
        String subject = "Portal Subject " + System.nanoTime();
        String body = "Hello from the Rust SMTP portal test.";
        smtpSend("boxa", subject, body);

        try (Wire w = new Wire(pop3Port)) {
            assertTrue(w.read().startsWith("+OK"), "POP3 问候失败");
            w.command("USER boxa");
            assertTrue(w.read().startsWith("+OK"), "USER 应成功");
            w.command("PASS pa");
            assertTrue(w.read().startsWith("+OK"), "PASS 应成功");
            w.command("STAT");
            String stat = w.read();
            assertTrue(stat.startsWith("+OK 1 "), "投递后 INBOX 应恰好 1 封，实际: " + stat);
            w.command("LIST");
            String listHead = w.read();
            assertTrue(listHead.startsWith("+OK 1 "), "LIST 首行失败: " + listHead);
            String list1 = w.read();
            assertTrue(list1.startsWith("1 "), "LIST 应列出编号 1: " + list1);
            assertEquals(".", w.read(), "LIST 多行应以 . 结束");
            w.command("RETR 1");
            assertTrue(w.read().startsWith("+OK"), "RETR 失败");
            String content = String.join("\n", w.readUntilDot());
            assertTrue(content.contains(subject), "RETR 内容应含主题 " + subject);
            assertTrue(content.contains(body), "RETR 内容应含正文");
            w.command("QUIT");
            assertTrue(w.read().startsWith("+OK"));
        }
    }

    @Test
    void imapFetchSelectCreateFolder() throws IOException {
        String subject = "IMAP Subject " + System.nanoTime();
        smtpSend("boxb", subject, "imap body payload");

        try (Wire w = new Wire(imapPort)) {
            assertTrue(w.read().startsWith("* OK"), "IMAP 问候失败");
            w.command("A1 LOGIN boxb pb");
            assertTrue(w.read().startsWith("A1 OK"), "LOGIN 应成功");
            w.command("A2 LIST \"\" \"*\"");
            assertTrue(w.read().startsWith("* LIST"), "LIST 应先回未编号行: ");
            assertTrue(w.read().startsWith("A2 OK"), "LIST 应成功");

            w.command("A3 SELECT INBOX");
            boolean sawExists = false;
            String line;
            while (!(line = w.read()).startsWith("A3 ")) {
                if (line.startsWith("* ") && line.endsWith(" EXISTS")) {
                    sawExists = true;
                    assertTrue(line.startsWith("* 1 "), "SELECT 后应存在 1 封，实际: " + line);
                }
            }
            assertTrue(sawExists, "SELECT 应回 EXISTS 未编号行");
            assertTrue(line.startsWith("A3 OK"), "SELECT 应成功: " + line);

            w.command("A4 FETCH 1 (BODY[])");
            boolean sawFetch = false;
            assertTrue(!(line = w.read()).isEmpty());
            while (!line.startsWith("A4 ")) {
                if (line.startsWith("* 1 FETCH")) {
                    sawFetch = true;
                }
                line = w.read();
            }
            assertTrue(sawFetch, "FETCH 应回 1 封的未编号行: " + line);

            w.command("A5 CREATE \"Archive\"");
            assertTrue(w.read().startsWith("A5 OK"), "CREATE 应成功");
            w.command("A6 STATUS \"Archive\" (MESSAGES)");
            assertTrue(w.read().startsWith("* STATUS"), "STATUS 应先回未编号行");
            assertTrue(w.read().startsWith("A6 OK"), "STATUS 应成功");
            w.command("A7 LOGOUT");
            assertTrue(w.read().startsWith("* BYE"));
            assertTrue(w.read().startsWith("A7 OK"));
        }
    }

    @Test
    void pop3DeleteThenImapSeesEmptyInbox() throws IOException {
        String subject = "DeleteMe " + System.nanoTime();
        smtpSend("boxc", subject, "to be deleted");

        try (Wire w = new Wire(pop3Port)) {
            assertTrue(w.read().startsWith("+OK"));
            w.command("USER boxc");
            w.read();
            w.command("PASS pc");
            w.read();
            w.command("STAT");
            assertTrue(w.read().startsWith("+OK 1 "), "删除前应 1 封");
            w.command("DELE 1");
            assertTrue(w.read().startsWith("+OK"), "DELE 应成功");
            w.command("RSET");
            assertTrue(w.read().startsWith("+OK"), "RSET 应成功");
            w.command("STAT");
            assertTrue(w.read().startsWith("+OK 1 "), "RSET 撤销后仍 1 封");
            w.command("DELE 1");
            assertTrue(w.read().startsWith("+OK"), "DELE 应成功");
            w.command("QUIT");
            assertTrue(w.read().startsWith("+OK"));
        }

        try (Wire w = new Wire(imapPort)) {
            assertTrue(w.read().startsWith("* OK"));
            w.command("B1 LOGIN boxc pc");
            assertTrue(w.read().startsWith("B1 OK"), "LOGIN 应成功");
            w.command("B2 SELECT INBOX");
            boolean sawZero = false;
            String line;
            while (!(line = w.read()).startsWith("B2 ")) {
                if (line.startsWith("* ") && line.endsWith(" EXISTS")) {
                    sawZero = line.startsWith("* 0 ");
                }
            }
            assertTrue(sawZero, "POP3 QUIT 提交删除后 INBOX 应为 0 封，实际: " + line);
            w.command("B3 LOGOUT");
            w.read();
            w.read();
        }
    }

    private void smtpSend(String recipient, String subject, String body) throws IOException {
        try (Wire s = new Wire(smtpPort)) {
            assertEquals("220", s.greeting().substring(0, 3));
            s.command("EHLO portal.test");
            s.readUntilContinuationEnds();
            s.command("AUTH PLAIN " + Base64.getEncoder().encodeToString(
                    ("\0admin\0admin").getBytes(StandardCharsets.UTF_8)));
            assertEquals("235", s.read().substring(0, 3));
            s.command("MAIL FROM:<sender@portal.test>");
            assertEquals("250", s.read().substring(0, 3));
            s.command("RCPT TO:<" + recipient + "@localhost>");
            assertEquals("250", s.read().substring(0, 3));
            s.command("DATA");
            assertEquals("354", s.read().substring(0, 3));
            s.sendRaw("Subject: " + subject);
            s.sendRaw("Date: Mon, 21 Dec 2026 09:00:00 +0000");
            s.sendRaw("From: sender@portal.test");
            s.sendRaw("Message-ID: <" + System.nanoTime() + "@portal.test>");
            s.sendRaw("");
            s.sendRaw(body);
            s.sendRaw(".");
            assertEquals("250", s.read().substring(0, 3));
            s.command("QUIT");
            assertEquals("221", s.read().substring(0, 3));
        }
    }

    /**
     * 极简行协议客户端（真实 Socket，不 mock）。
     */
    private static final class Wire implements AutoCloseable {
        private final Socket socket;
        private final BufferedReader reader;
        private final OutputStream writer;

        Wire(int port) throws IOException {
            socket = new Socket("127.0.0.1", port);
            socket.setSoTimeout(15_000);
            reader = new BufferedReader(new InputStreamReader(socket.getInputStream(), StandardCharsets.UTF_8));
            writer = socket.getOutputStream();
        }

        String greeting() throws IOException {
            String line = reader.readLine();
            if (line == null) {
                throw new IOException("连接被关闭");
            }
            return line.strip();
        }

        String read() throws IOException {
            String line = reader.readLine();
            if (line == null) {
                throw new IOException("连接被关闭");
            }
            return line.strip();
        }

        void command(String cmd) throws IOException {
            writer.write((cmd + "\r\n").getBytes(StandardCharsets.UTF_8));
            writer.flush();
        }

        void sendRaw(String line) throws IOException {
            writer.write((line + "\r\n").getBytes(StandardCharsets.UTF_8));
            writer.flush();
        }

        /** 读完整段多行响应（如 SMTP EHLO/IMAP 未编号行），直到最后一行是标准单行响应。 */
        void readUntilContinuationEnds() throws IOException {
            String line;
            do {
                line = read();
            } while (line.startsWith("250-"));
        }

        /** 读 POP3 多行响应（以 . 结尾）。 */
        List<String> readUntilDot() throws IOException {
            List<String> lines = new ArrayList<>();
            String line;
            while (!(line = read()).equals(".")) {
                lines.add(line);
            }
            return lines;
        }

        @Override
        public void close() {
            try {
                writer.write("QUIT\r\n".getBytes(StandardCharsets.UTF_8));
                writer.flush();
            } catch (IOException ignored) {
                // 已断开
            }
            try {
                socket.close();
            } catch (IOException ignored) {
                // ignore
            }
        }
    }
}
