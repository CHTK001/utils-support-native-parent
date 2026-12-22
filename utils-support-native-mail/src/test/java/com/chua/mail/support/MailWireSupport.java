package com.chua.mail.support;

import com.chua.common.support.network.server.Server;
import com.chua.mail.support.server.MailEngineStore;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Base64;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * 邮件服务器测试夹具：真实 Socket 的极简行协议客户端 + 投递/启动辅助。
 *
 * <p>三个协议测试类共用本夹具，断言口径统一：所有交互走真实 TCP，
 * 不 mock 服务端与存储。邮件服务器在进程内共享配置与存储，因此测试统一
 * 使用固定账号 {@code wire}，并在每个用例前清空其 INBOX，避免用例顺序影响结果。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
final class MailWireSupport {

    /**
     * SMTP 投递账号密码（{@code admin} 由 SMTP 认证使用）。
     */
    static final String ADMIN = "admin";

    /**
     * 协议测试专用账号；口令与账号相同，便于 POP3/IMAP 用例直接登录。
     */
    static final String TEST_USER = "wire";

    /**
     * 协议测试专用口令。
     */
    static final String TEST_PASSWORD = "wire";

    static {
        configure();
    }

    private MailWireSupport() {
    }

    /**
     * 配置测试账号与小报文上限；必须在首个服务器启动前调用。
     */
    static void configure() {
        System.setProperty("mail.server.users",
                "[{\"name\":\"admin\",\"password\":\"admin\"},"
                        + "{\"name\":\"boxa\",\"password\":\"pa\"},"
                        + "{\"name\":\"boxb\",\"password\":\"pb\"},"
                        + "{\"name\":\"boxc\",\"password\":\"pc\"},"
                        + "{\"name\":\"wire\",\"password\":\"wire\"}]");
        System.setProperty("mail.server.max-message-size", "65536");
    }

    /**
     * 固定测试账号名。
     *
     * @return 测试账号
     */
    static String uniqueAccount() {
        return TEST_USER;
    }

    /**
     * 取一个当前空闲的本地端口。
     *
     * @return 端口号
     * @throws IOException 无法绑定
     */
    static int freePort() throws IOException {
        try (java.net.ServerSocket probe = new java.net.ServerSocket(0, 1, java.net.InetAddress.getLoopbackAddress())) {
            return probe.getLocalPort();
        }
    }

    /**
     * 启动一个邮件协议服务器。
     *
     * @param type 协议类型（smtp / pop3 / imap）
     * @return 已启动的服务器
     */
    static Server start(String type) {
        Server server = Server.builder().type(type).host("127.0.0.1").port(0).build();
        server.start();
        return server;
    }

    /**
     * 关闭服务器，异常不外抛（清理阶段不应掩盖断言结果）。
     *
     * @param server 服务器，可为 null
     */
    static void closeQuiet(Server server) {
        if (server == null) {
            return;
        }
        try {
            server.stop();
        } catch (Throwable ignored) {
            // 清理失败不阻断其它断言
        }
        try {
            server.close();
        } catch (Throwable ignored) {
            // 同上
        }
    }

    /**
     * 等待条件成立。
     *
     * @param condition 条件
     * @param timeoutMs 超时毫秒
     * @return 是否在超时前成立
     */
    static boolean await(java.util.function.BooleanSupplier condition, long timeoutMs) {
        long deadline = System.currentTimeMillis() + timeoutMs;
        while (System.currentTimeMillis() < deadline) {
            if (condition.getAsBoolean()) {
                return true;
            }
            try {
                Thread.sleep(25L);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                return condition.getAsBoolean();
            }
        }
        return condition.getAsBoolean();
    }

    /**
     * 清空指定账号的 INBOX，供共享账号测试在用例之间隔离数据。
     *
     * @param user 账号
     */
    static void clearMailbox(String user) {
        MailEngineStore store = MailEngineStore.shared();
        String json = store.listMessages(user, "INBOX");
        Matcher matcher = Pattern.compile("\"id\"\\s*:\\s*(\\d+)").matcher(json);
        List<Long> ids = new ArrayList<>();
        while (matcher.find()) {
            ids.add(Long.parseLong(matcher.group(1)));
        }
        for (Long id : ids) {
            store.delete(user, "INBOX", id);
        }
    }

    /**
     * 经 SMTP 投递一封邮件（AUTH PLAIN），返回后保证服务端已应答 250。
     *
     * @param smtpPort SMTP 端口
     * @param user     SMTP 认证账号
     * @param password SMTP 认证密码
     * @param rcpts    收件人 local-part 列表
     * @param headers  除 Subject 之外的额外头（每项已含 "Name: value"）
     * @param subject  主题
     * @param body     正文各行
     */
    static void smtpSend(int smtpPort, String user, String password, List<String> rcpts,
                         List<String> headers, String subject, List<String> body) {
        try (Wire w = new Wire(smtpPort)) {
            requireStatus(w.greeting(), "220", "SMTP 问候");
            w.command("EHLO mail-test.local");
            w.readMulti("250-");
            String cred = Base64.getEncoder().encodeToString(
                    ("\0" + user + "\0" + password).getBytes(StandardCharsets.UTF_8));
            w.command("AUTH PLAIN " + cred);
            requireStatus(w.read(), "235", "SMTP AUTH");
            w.command("MAIL FROM:<sender@mail-test.local>");
            requireStatus(w.read(), "250", "MAIL FROM");
            for (String rcpt : rcpts) {
                w.command("RCPT TO:<" + rcpt + "@localhost>");
                requireStatus(w.read(), "250", "RCPT TO " + rcpt);
            }
            w.command("DATA");
            requireStatus(w.read(), "354", "DATA");
            w.sendRaw("Subject: " + subject);
            w.sendRaw("Date: Mon, 21 Dec 2026 09:00:00 +0000");
            w.sendRaw("From: Sender <sender@mail-test.local>");
            w.sendRaw("To: " + String.join(", ", rcpts.stream().map(r -> r + "@localhost").toList()));
            w.sendRaw("Message-ID: <" + UUID.randomUUID() + "@mail-test.local>");
            for (String header : headers) {
                w.sendRaw(header);
            }
            w.sendRaw("");
            for (String line : body) {
                w.sendDataLine(line);
            }
            w.sendRaw(".");
            requireStatus(w.read(), "250", "DATA 结束");
            w.command("QUIT");
            w.read();
        } catch (IOException e) {
            throw new IllegalStateException("SMTP 投递失败: " + e.getMessage(), e);
        }
    }

    /**
     * 投递一封最简邮件。
     *
     * @param smtpPort SMTP 端口
     * @param rcpt     收件人 local-part
     * @param subject  主题
     * @param bodyLine 正文单行
     */
    static void smtpSend(int smtpPort, String rcpt, String subject, String bodyLine) {
        smtpSend(smtpPort, ADMIN, ADMIN, List.of(rcpt), List.of(), subject, List.of(bodyLine));
    }

    /**
     * 投递一封多行正文邮件。
     *
     * @param smtpPort SMTP 端口
     * @param rcpt     收件人 local-part
     * @param subject  主题
     * @param body     正文各行
     */
    static void smtpSend(int smtpPort, String rcpt, String subject, List<String> body) {
        smtpSend(smtpPort, ADMIN, ADMIN, List.of(rcpt), List.of(), subject, body);
    }

    /**
     * 断言状态码前缀。
     *
     * @param line     响应行
     * @param expected 期望前缀
     * @param what     断言描述
     */
    static void requireStatus(String line, String expected, String what) {
        if (!line.startsWith(expected)) {
            throw new AssertionError(what + " 期望 " + expected + "，实际: " + line);
        }
    }

    /**
     * 真实 Socket 行协议客户端。
     */
    static final class Wire implements AutoCloseable {

        private final Socket socket;
        private final BufferedReader reader;
        private final OutputStream writer;
        private int readTimeoutMs = 15_000;

        Wire(int port) throws IOException {
            socket = new Socket("127.0.0.1", port);
            socket.setSoTimeout(readTimeoutMs);
            socket.setTcpNoDelay(true);
            reader = new BufferedReader(new InputStreamReader(socket.getInputStream(), StandardCharsets.UTF_8));
            writer = socket.getOutputStream();
        }

        void readTimeout(int ms) throws IOException {
            readTimeoutMs = ms;
            socket.setSoTimeout(ms);
        }

        String greeting() throws IOException {
            return read();
        }

        String read() throws IOException {
            String line = reader.readLine();
            if (line == null) {
                throw new IOException("连接被关闭");
            }
            return line.strip();
        }

        /**
         * 读取多行响应直到终止行（POP3 以 `.` 结束，SMTP 以非 `250-` 结束，IMAP 以 tag 结束）。
         *
         * @param continuationPrefix 续行前缀，如 {@code 250-}
         * @return 全部行
         */
        List<String> readMulti(String continuationPrefix) throws IOException {
            List<String> lines = new ArrayList<>();
            String line;
            do {
                line = read();
                lines.add(line);
            } while (line.startsWith(continuationPrefix));
            return lines;
        }

        /**
         * 读取带标签的多行响应：返回包含标签行的全部行。
         *
         * @param tag 标签
         * @return 行列表
         */
        List<String> readTagged(String tag) throws IOException {
            List<String> lines = new ArrayList<>();
            String line;
            do {
                line = read();
                lines.add(line);
            } while (!line.startsWith(tag + " "));
            return lines;
        }

        List<String> readUntilDot() throws IOException {
            List<String> lines = new ArrayList<>();
            String line;
            while (!(line = read()).equals(".")) {
                lines.add(line);
            }
            return lines;
        }

        void command(String cmd) throws IOException {
            writer.write((cmd + "\r\n").getBytes(StandardCharsets.UTF_8));
            writer.flush();
        }

        void sendRaw(String line) throws IOException {
            writer.write((line + "\r\n").getBytes(StandardCharsets.UTF_8));
            writer.flush();
        }

        /**
         * 发送 SMTP DATA 正文行，并按 RFC 5321 对行首点执行 dot-stuffing。
         *
         * @param line 正文行
         * @throws IOException 写失败
         */
        void sendDataLine(String line) throws IOException {
            sendRaw(line.startsWith(".") ? "." + line : line);
        }

        /**
         * 发一行命令并读取首个响应行。
         *
         * @param cmd 命令
         * @return 首行响应
         */
        String cmd(String cmd) throws IOException {
            command(cmd);
            return read();
        }

        @Override
        public void close() {
            try {
                socket.close();
            } catch (IOException ignored) {
                // ignore
            }
        }
    }

    /**
     * 便捷：把 {@code Map.of} 风格的头转成头行。
     *
     * @param headers 头
     * @return 头行列表
     */
    static List<String> headerLines(Map<String, String> headers) {
        List<String> lines = new ArrayList<>();
        headers.forEach((k, v) -> lines.add(k + ": " + v));
        return lines;
    }
}
