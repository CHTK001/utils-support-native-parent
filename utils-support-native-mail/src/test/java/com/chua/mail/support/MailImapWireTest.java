package com.chua.mail.support;

import com.chua.common.support.network.server.Server;
import com.chua.mail.support.MailWireSupport.Wire;
import com.chua.mail.support.server.MailEngineStore;
import org.junit.jupiter.api.AfterAll;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.List;
import java.util.UUID;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import static com.chua.mail.support.MailWireSupport.TEST_PASSWORD;
import static com.chua.mail.support.MailWireSupport.TEST_USER;
import static com.chua.mail.support.MailWireSupport.closeQuiet;
import static com.chua.mail.support.MailWireSupport.start;
import static com.chua.mail.support.MailWireSupport.uniqueAccount;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

/**
 * IMAP 线协议测试：经 common {@code Server} SPI 启动真实服务器，用标准 IMAP 命令交互。
 *
 * <p>覆盖登录与命令状态、SELECT/EXAMINE/STATUS、FETCH/STORE/SEARCH、APPEND 字面量、
 * COPY、UID 命令、EXPUNGE/CLOSE 删除事务，以及文件夹的创建、列举、重命名和删除。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
class MailImapWireTest {

    private static final Pattern UID_PATTERN = Pattern.compile("UID (\\d+)");

    private static final List<String> CREATED_FOLDERS = new CopyOnWriteArrayList<>();

    private static Server smtp;

    private static Server imap;

    @BeforeAll
    static void setup() throws IOException {
        smtp = start("smtp");
        imap = start("imap");
        assertTrue(smtp.getPort() > 0, "SMTP 应回写实际端口");
        assertTrue(imap.getPort() > 0, "IMAP 应回写实际端口");
    }

    @AfterAll
    static void teardown() {
        closeQuiet(smtp);
        closeQuiet(imap);
    }

    @BeforeEach
    void clearMailbox() {
        MailWireSupport.clearMailbox(uniqueAccount());
    }

    @AfterEach
    void clearFolders() {
        MailEngineStore store = MailEngineStore.shared();
        for (String folder : CREATED_FOLDERS) {
            store.deleteFolder(uniqueAccount(), folder);
        }
        CREATED_FOLDERS.clear();
    }

    private static int port() {
        return imap.getPort();
    }

    private static void smtpSend(String rcpt, String subject, List<String> body) {
        MailWireSupport.smtpSend(smtp.getPort(), rcpt, subject, body);
    }

    private static void smtpSend(String rcpt, String subject, String bodyLine) {
        MailWireSupport.smtpSend(smtp.getPort(), rcpt, subject, bodyLine);
    }

    private static String newFolder(String prefix) {
        String folder = prefix + "-" + System.nanoTime();
        CREATED_FOLDERS.add(folder);
        return folder;
    }


    private static void login(Wire w) throws IOException {
        String greeting = w.greeting();
        assertTrue(greeting.startsWith("* OK"), "IMAP 问候失败: " + greeting);
        List<String> lines = command(w, "L1", "LOGIN " + TEST_USER + " " + TEST_PASSWORD);
        assertTaggedOk(lines, "L1", "LOGIN");
    }

    private static List<String> command(Wire w, String tag, String text) throws IOException {
        w.command(tag + " " + text);
        return w.readTagged(tag);
    }

    private static List<String> append(Wire w, String tag, String folder, String raw) throws IOException {
        byte[] data = raw.getBytes(StandardCharsets.UTF_8);
        w.command(tag + " APPEND \"" + folder + "\" {" + data.length + "}");
        String continuation = w.read();
        assertTrue(continuation.startsWith("+"), "APPEND 应回续行提示，实际: " + continuation);
        w.sendRaw(raw);
        return w.readTagged(tag);
    }

    private static String rawMessage(String subject, String body) {
        return "Subject: " + subject + "\r\n"
                + "From: Appender <append@test.local>\r\n"
                + "To: wire@localhost\r\n"
                + "Date: Mon, 21 Dec 2026 10:00:00 +0000\r\n"
                + "Message-ID: <" + UUID.randomUUID() + "@wire.test>\r\n"
                + "\r\n"
                + body + "\r\n";
    }

    private static void assertTaggedOk(List<String> lines, String tag, String what) {
        String last = lines.get(lines.size() - 1);
        assertTrue(last.startsWith(tag + " OK"), what + " 应成功，实际末行: " + last);
    }

    private static boolean hasLine(List<String> lines, String fragment) {
        for (String line : lines) {
            if (line.contains(fragment)) {
                return true;
            }
        }
        return false;
    }

    private static String searchResult(Wire w, String tag, String criteria) throws IOException {
        List<String> lines = command(w, tag, "SEARCH " + criteria);
        assertTaggedOk(lines, tag, "SEARCH " + criteria);
        String result = null;
        for (String line : lines) {
            if (line.startsWith("* SEARCH")) {
                result = line.length() <= "* SEARCH".length()
                        ? ""
                        : line.substring("* SEARCH".length()).trim();
            }
        }
        assertNotNull(result, "SEARCH 应返回未编号行");
        return result;
    }

    private static String uidOf(List<String> fetchLines) {
        for (String line : fetchLines) {
            Matcher matcher = UID_PATTERN.matcher(line);
            if (matcher.find()) {
                return matcher.group(1);
            }
        }
        throw new AssertionError("FETCH 响应中未找到 UID: " + fetchLines);
    }

    @Test
    void capabilityLoginAndLogoutUseTaggedResponses() throws IOException {
        try (Wire w = new Wire(port())) {
            String greeting = w.greeting();
            assertTrue(greeting.startsWith("* OK"), "问候应以 * OK 开头: " + greeting);

            List<String> cap = command(w, "A1", "CAPABILITY");
            assertTrue(hasLine(cap, "* CAPABILITY IMAP4rev1"), "CAPABILITY 应宣告 IMAP4rev1");
            assertTrue(hasLine(cap, "AUTH=PLAIN"), "CAPABILITY 应宣告 AUTH=PLAIN");
            assertTaggedOk(cap, "A1", "CAPABILITY");

            List<String> login = command(w, "A2", "LOGIN " + TEST_USER + " " + TEST_PASSWORD);
            assertTaggedOk(login, "A2", "LOGIN");

            List<String> logout = command(w, "A3", "LOGOUT");
            assertTrue(hasLine(logout, "* BYE"), "LOGOUT 应先回 * BYE");
            assertTaggedOk(logout, "A3", "LOGOUT");
        }
    }

    @Test
    void authenticatedStateRejectsBadLoginAndMalformedCommands() throws IOException {
        try (Wire w = new Wire(port())) {
            w.greeting();
            List<String> before = command(w, "A1", "SELECT INBOX");
            assertTrue(before.get(before.size() - 1).startsWith("A1 NO"), "未登录 SELECT 应被拒绝");

            List<String> bad = command(w, "A2", "LOGIN " + TEST_USER + " wrong");
            assertTrue(bad.get(bad.size() - 1).startsWith("A2 NO"), "错误口令应登录失败");

            List<String> ok = command(w, "A3", "LOGIN " + TEST_USER + " " + TEST_PASSWORD);
            assertTaggedOk(ok, "A3", "LOGIN");

            List<String> unknown = command(w, "A4", "NO_SUCH_COMMAND");
            assertTrue(unknown.get(unknown.size() - 1).startsWith("A4 BAD"), "未知命令应回 BAD");

            w.command("BROKEN");
            String malformed = w.read();
            assertTrue(malformed.startsWith("* BAD"), "缺少标签的命令应回未编号 BAD: " + malformed);
        }
    }

    @Test
    void authPlainChallengeAcceptsValidCredentials() throws IOException {
        try (Wire w = new Wire(port())) {
            w.greeting();
            w.command("A1 AUTHENTICATE PLAIN");
            String challenge = w.read();
            assertTrue(challenge.startsWith("+"), "AUTHENTICATE PLAIN 应回续行挑战: " + challenge);
            String token = Base64.getEncoder().encodeToString(
                    ("\0" + TEST_USER + "\0" + TEST_PASSWORD).getBytes(StandardCharsets.UTF_8));
            w.command(token);
            String result = w.read();
            assertTrue(result.startsWith("A1 OK"), "AUTHENTICATE PLAIN 应成功: " + result);
        }
    }

    @Test
    void selectExamineAndStatusReflectMailboxState() throws IOException {
        String subject = "Status " + System.nanoTime();
        smtpSend(uniqueAccount(), subject, List.of("line one", "line two"));

        try (Wire w = new Wire(port())) {
            login(w);
            List<String> select = command(w, "A2", "SELECT INBOX");
            assertTrue(hasLine(select, "* FLAGS (\\Answered \\Flagged \\Deleted \\Seen \\Draft)"),
                    "SELECT 应宣告系统标志");
            assertTrue(hasLine(select, "* 1 EXISTS"), "SELECT 应报告 1 封邮件");
            assertTrue(hasLine(select, "[UIDVALIDITY 1]"), "SELECT 应报告 UIDVALIDITY");
            assertTrue(hasLine(select, "[UIDNEXT "), "SELECT 应报告 UIDNEXT");
            assertTrue(hasLine(select, "[UNSEEN 1]"), "SELECT 应报告未读邮件");
            assertTrue(select.get(select.size() - 1).contains("[READ-WRITE]"), "SELECT 应可读写");
            assertTaggedOk(select, "A2", "SELECT");

            List<String> status = command(w, "A3", "STATUS INBOX (MESSAGES UNSEEN UIDNEXT UIDVALIDITY)");
            assertTrue(hasLine(status, "* STATUS \"INBOX\" (MESSAGES 1 RECENT 0 UIDNEXT "),
                    "STATUS 应返回 INBOX 计数: " + status);
            assertTrue(hasLine(status, " UNSEEN 1)"), "STATUS 应返回未读计数: " + status);
            assertTaggedOk(status, "A3", "STATUS");

            List<String> examine = command(w, "A4", "EXAMINE INBOX");
            assertTrue(examine.get(examine.size() - 1).contains("[READ-ONLY]"), "EXAMINE 应只读");
            assertTaggedOk(examine, "A4", "EXAMINE");
        }
    }

    @Test
    void fetchReturnsEnvelopeMetadataAndBodyStructure() throws IOException {
        String subject = "FetchSubject " + System.nanoTime();
        smtpSend(uniqueAccount(), subject, List.of("fetch body line"));

        try (Wire w = new Wire(port())) {
            login(w);
            List<String> select = command(w, "A2", "SELECT INBOX");
            assertTaggedOk(select, "A2", "SELECT");

            List<String> fetch = command(w, "A3",
                    "FETCH 1 (UID FLAGS RFC822.SIZE INTERNALDATE ENVELOPE BODYSTRUCTURE)");
            assertTaggedOk(fetch, "A3", "FETCH");
            assertTrue(hasLine(fetch, "* 1 FETCH"), "FETCH 应返回第 1 封的未编号行");
            assertTrue(hasLine(fetch, "UID "), "FETCH 应包含 UID");
            assertTrue(hasLine(fetch, "FLAGS ()"), "新邮件不应带标志");
            assertTrue(hasLine(fetch, "RFC822.SIZE "), "FETCH 应包含 RFC822.SIZE");
            assertTrue(hasLine(fetch, "INTERNALDATE \""), "FETCH 应包含 INTERNALDATE");
            assertTrue(hasLine(fetch, "ENVELOPE ("), "FETCH 应包含 ENVELOPE");
            assertTrue(hasLine(fetch, subject), "ENVELOPE 应包含主题: " + fetch);
            assertTrue(hasLine(fetch, "BODYSTRUCTURE (\"text\""), "FETCH 应包含 BODYSTRUCTURE");
        }
    }

    @Test
    void storeFlagsDriveSearchAndSilentVariants() throws IOException {
        String alpha = "AlphaReport" + System.nanoTime();
        String beta = "BetaNote" + System.nanoTime();
        smtpSend(uniqueAccount(), alpha, List.of("alpha unique body"));
        smtpSend(uniqueAccount(), beta, List.of("beta unique body"));

        try (Wire w = new Wire(port())) {
            login(w);
            assertTaggedOk(command(w, "A2", "SELECT INBOX"), "A2", "SELECT");

            List<String> store = command(w, "A3", "STORE 1 +FLAGS (\\Seen \\Flagged)");
            assertTaggedOk(store, "A3", "STORE +FLAGS");
            assertTrue(hasLine(store, "* 1 FETCH (FLAGS ("), "STORE 应回显新标志: " + store);
            assertTrue(hasLine(store, "\\Seen") && hasLine(store, "\\Flagged"),
                    "STORE 应同时加入 Seen 与 Flagged");

            assertEquals("1", searchResult(w, "A4", "SEEN"), "SEEN 应命中第 1 封");
            assertEquals("1", searchResult(w, "A5", "FLAGGED"), "FLAGGED 应命中第 1 封");
            assertEquals("2", searchResult(w, "A6", "UNSEEN"), "UNSEEN 应只命中第 2 封");
            assertEquals("1", searchResult(w, "A7", "SUBJECT \"" + alpha + "\""), "SUBJECT 搜索应命中第 1 封");
            assertEquals("2", searchResult(w, "A8", "BODY \"beta unique\""), "BODY 搜索应命中第 2 封");

            List<String> remove = command(w, "A9", "STORE 1 -FLAGS (\\Flagged)");
            assertTaggedOk(remove, "A9", "STORE -FLAGS");
            assertFalse(hasLine(remove, "\\Flagged"), "-FLAGS 后不应再回显 Flagged");
            assertEquals("1 2", searchResult(w, "A10", "UNFLAGGED"), "UNFLAGGED 应命中两封");
            assertEquals("1", searchResult(w, "A11", "SEEN"), "移除 Flagged 不应影响 Seen");

            List<String> silent = command(w, "A12", "STORE 1 FLAGS.SILENT (\\Draft)");
            assertFalse(hasLine(silent, "* 1 FETCH"), ".SILENT 不应回显未编号 FETCH 行");
            assertTaggedOk(silent, "A12", "STORE FLAGS.SILENT");
            assertEquals("1", searchResult(w, "A13", "DRAFT"), "FLAGS.SILENT 应替换为 Draft");
            assertEquals("1 2", searchResult(w, "A14", "UNSEEN"), "替换标志后两封都应未读");
        }
    }

    @Test
    void appendLiteralThenSearchAndCopyBetweenFolders() throws IOException {
        String source = newFolder("AppendSource");
        String dest = newFolder("AppendDest");
        String subject = "AppendedSubject" + System.nanoTime();
        String raw = rawMessage(subject, "appended unique body");

        try (Wire w = new Wire(port())) {
            login(w);
            assertTaggedOk(command(w, "A2", "CREATE \"" + source + "\""), "A2", "CREATE source");
            assertTaggedOk(command(w, "A3", "CREATE \"" + dest + "\""), "A3", "CREATE dest");

            List<String> appended = append(w, "A4", source, raw);
            assertTaggedOk(appended, "A4", "APPEND");

            List<String> status = command(w, "A5", "STATUS \"" + source + "\" (MESSAGES UNSEEN)");
            assertTrue(hasLine(status, "MESSAGES 1"), "APPEND 后源文件夹应有 1 封: " + status);
            assertTrue(hasLine(status, " UNSEEN 1)"), "APPEND 后邮件应未读: " + status);
            assertTaggedOk(status, "A5", "STATUS source");

            assertTaggedOk(command(w, "A6", "SELECT \"" + source + "\""), "A6", "SELECT source");
            assertEquals("1", searchResult(w, "A7", "BODY \"appended unique\""), "BODY 搜索应命中 APPEND 邮件");
            List<String> fetch = command(w, "A8", "FETCH 1 (UID ENVELOPE)");
            assertTrue(hasLine(fetch, subject), "APPEND 邮件的 ENVELOPE 应包含主题: " + fetch);
            assertTrue(hasLine(fetch, "Appender"), "APPEND 邮件的 ENVELOPE 应包含发件人");

            List<String> copy = command(w, "A9", "COPY 1 \"" + dest + "\"");
            assertTrue(copy.get(copy.size() - 1).contains("(1)"), "COPY 应报告复制 1 封: " + copy);
            assertTaggedOk(copy, "A9", "COPY");

            List<String> destStatus = command(w, "A10", "STATUS \"" + dest + "\" (MESSAGES)");
            assertTrue(hasLine(destStatus, "MESSAGES 1"), "COPY 后目标文件夹应有 1 封: " + destStatus);
            assertTaggedOk(destStatus, "A10", "STATUS dest");
            assertTaggedOk(command(w, "A11", "SELECT \"" + dest + "\""), "A11", "SELECT dest");
            assertEquals("1", searchResult(w, "A12", "SUBJECT \"" + subject + "\""),
                    "COPY 后目标文件夹应可搜索到同一主题");
        }
    }

    @Test
    void uidCommandsAddressMessagesByUidAndUidSearchReturnsUids() throws IOException {
        String subject = "UidSubject" + System.nanoTime();
        String dest = newFolder("UidDest");
        smtpSend(uniqueAccount(), subject, List.of("uid body"));

        try (Wire w = new Wire(port())) {
            login(w);
            assertTaggedOk(command(w, "A2", "CREATE \"" + dest + "\""), "A2", "CREATE");
            assertTaggedOk(command(w, "A3", "SELECT INBOX"), "A3", "SELECT");
            List<String> initial = command(w, "A4", "FETCH 1 (UID)");
            String uid = uidOf(initial);

            List<String> fetch = command(w, "A5", "UID FETCH " + uid + " (UID FLAGS)");
            assertTaggedOk(fetch, "A5", "UID FETCH");
            assertTrue(hasLine(fetch, "* 1 FETCH"), "UID FETCH 应返回序列号 1 的未编号行");
            assertTrue(hasLine(fetch, "UID " + uid), "UID FETCH 应返回目标 UID");

            List<String> store = command(w, "A6", "UID STORE " + uid + " +FLAGS (\\Seen)");
            assertTaggedOk(store, "A6", "UID STORE");
            assertTrue(hasLine(store, "\\Seen"), "UID STORE 应回显 Seen");

            assertEquals("1", searchResult(w, "A7", "SEEN"), "普通 SEARCH 应返回序列号");
            List<String> uidSearch = command(w, "A8", "UID SEARCH SEEN");
            assertTaggedOk(uidSearch, "A8", "UID SEARCH");
            assertTrue(uidSearch.contains("* SEARCH " + uid), "UID SEARCH 应返回 UID 而不是序列号: " + uidSearch);

            List<String> copy = command(w, "A9", "UID COPY " + uid + " \"" + dest + "\"");
            assertTaggedOk(copy, "A9", "UID COPY");
            assertTrue(copy.get(copy.size() - 1).contains("(1)"), "UID COPY 应报告复制 1 封: " + copy);
            List<String> status = command(w, "A10", "STATUS \"" + dest + "\" (MESSAGES)");
            assertTrue(hasLine(status, "MESSAGES 1"), "UID COPY 后目标应有 1 封: " + status);
        }
    }

    @Test
    void expungeAndCloseRemoveOnlyDeletedMessages() throws IOException {
        smtpSend(uniqueAccount(), "DeleteOne " + System.nanoTime(), "first");
        smtpSend(uniqueAccount(), "DeleteTwo " + System.nanoTime(), "second");

        try (Wire w = new Wire(port())) {
            login(w);
            assertTaggedOk(command(w, "A2", "SELECT INBOX"), "A2", "SELECT");
            List<String> mark = command(w, "A3", "STORE 1 +FLAGS (\\Deleted)");
            assertTaggedOk(mark, "A3", "STORE Deleted");

            List<String> expunge = command(w, "A4", "EXPUNGE");
            assertTaggedOk(expunge, "A4", "EXPUNGE");
            assertTrue(hasLine(expunge, "* 1 EXPUNGE"), "EXPUNGE 应报告第 1 封被删除: " + expunge);
            List<String> status = command(w, "A5", "STATUS INBOX (MESSAGES)");
            assertTrue(hasLine(status, "MESSAGES 1"), "EXPUNGE 后 INBOX 应剩 1 封: " + status);
            assertEquals("", searchResult(w, "A6", "DELETED"), "EXPUNGE 后不应再有已删除邮件");

            assertTaggedOk(command(w, "A7", "SELECT INBOX"), "A7", "SELECT after expunge");
            assertTaggedOk(command(w, "A8", "STORE 1 +FLAGS (\\Deleted)"), "A8", "mark last");
            List<String> close = command(w, "A9", "CLOSE");
            assertTaggedOk(close, "A9", "CLOSE");
            assertTrue(hasLine(close, "* 1 EXPUNGE"), "CLOSE 应清理已删除邮件: " + close);
            List<String> finalStatus = command(w, "A10", "STATUS INBOX (MESSAGES)");
            assertTrue(hasLine(finalStatus, "MESSAGES 0"), "CLOSE 后 INBOX 应为空: " + finalStatus);

            List<String> noSelected = command(w, "A11", "EXPUNGE");
            assertTrue(noSelected.get(noSelected.size() - 1).startsWith("A11 NO"), "未选中邮箱时 EXPUNGE 应失败");
        }
    }

    @Test
    void folderLifecycleListsRenamesDeletesAndProtectsInbox() throws IOException {
        String base = newFolder("Wire Folder");
        String renamed = newFolder("Wire Archive");
        String subject = "FolderMove " + System.nanoTime();

        try (Wire w = new Wire(port())) {
            login(w);
            assertTaggedOk(command(w, "A2", "CREATE \"" + base + "\""), "A2", "CREATE");
            List<String> list = command(w, "A3", "LIST \"\" \"*\"");
            assertTaggedOk(list, "A3", "LIST");
            assertTrue(hasLine(list, "\"INBOX\""), "LIST 应始终包含 INBOX");
            assertTrue(hasLine(list, "\"" + base + "\""), "LIST 应包含新建文件夹: " + list);

            List<String> append = append(w, "A4", base, rawMessage(subject, "folder body"));
            assertTaggedOk(append, "A4", "APPEND");
            assertTaggedOk(command(w, "A5", "RENAME \"" + base + "\" \"" + renamed + "\""), "A5", "RENAME");

            List<String> afterRename = command(w, "A6", "LIST \"\" \"*\"");
            assertFalse(hasLine(afterRename, "\"" + base + "\""), "RENAME 后 LIST 不应再包含旧名: " + afterRename);
            assertTrue(hasLine(afterRename, "\"" + renamed + "\""), "RENAME 后 LIST 应包含新名: " + afterRename);
            List<String> status = command(w, "A7", "STATUS \"" + renamed + "\" (MESSAGES)");
            assertTrue(hasLine(status, "MESSAGES 1"), "RENAME 应保留文件夹内邮件: " + status);

            assertTaggedOk(command(w, "A8", "DELETE \"" + renamed + "\""), "A8", "DELETE");
            List<String> afterDelete = command(w, "A9", "LIST \"\" \"*\"");
            assertFalse(hasLine(afterDelete, "\"" + renamed + "\""), "DELETE 后 LIST 不应再包含该文件夹: " + afterDelete);

            List<String> inbox = command(w, "A10", "DELETE INBOX");
            assertTrue(inbox.get(inbox.size() - 1).startsWith("A10 NO"), "INBOX 不应允许删除");
        }
    }

}
