package com.chua.mail.support.server;

import com.chua.common.support.lang.datasource.engine.Engine;
import com.chua.common.support.lang.json.Json;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;

/**
 * 基于 common-starter {@link Engine} 的邮箱存储与账号校验，同时是 Rust 侧向上回调的 Java 对象。
 *
 * <p>Rust 的 SMTP / POP3 / IMAP 状态机只做线协议；每封邮件的存取、标志位、文件夹管理
 * 全部经本类的实例方法回调回来，落底到 {@code Engine}（默认 memory；宿主装配
 * file/h2/sqlite 等引擎时可用 {@code mail.server.engine} + {@code mail.server.jdbc-url} 切换）。
 * 进程内三个协议服务器共享同一个存储实例（经 {@link #shared()}），保证操作的是同一个邮箱。</p>
 *
 * <p>物理表：{@code mail_message}（邮件本体+信封摘要）、{@code mail_folder}（每用户文件夹）。
 * 表只在首次使用时创建；读写都是小表全量 + Java 侧过滤，不做跨引擎方言依赖。</p>
 *
 * @author CH
 * @since 4.0.0.43
 */
public final class MailEngineStore {

    /**
     * 日志
     */
    private static final Logger LOG = LoggerFactory.getLogger(MailEngineStore.class);

    /**
     * 邮件表 DDL。
     */
    private static final String CREATE_MESSAGE =
            "CREATE TABLE mail_message (id BIGINT PRIMARY KEY, uid BIGINT, user_name VARCHAR(128), "
                    + "folder VARCHAR(128), msgid VARCHAR(256), subject VARCHAR(512), from_addr VARCHAR(512), "
                    + "to_addrs VARCHAR(1024), cc_addrs VARCHAR(1024), date_header VARCHAR(512), "
                    + "internal_date BIGINT, size BIGINT, flags VARCHAR(64), raw_b64 TEXT)";

    /**
     * 文件夹表 DDL。
     */
    private static final String CREATE_FOLDER =
            "CREATE TABLE mail_folder (user_name VARCHAR(128), folder VARCHAR(128))";

    private static volatile MailEngineStore shared;

    /**
     * 底层引擎。
     */
    private final Engine engine;

    /**
     * 账号清单（name -> password）。
     */
    private final Map<String, String> users;

    /**
     * 主键发号。
     */
    private final AtomicLong idSeq = new AtomicLong();

    /**
     * 每 (user, folder) 的 IMAP UID 发号。
     */
    private final ConcurrentHashMap<String, AtomicLong> uidSeqs = new ConcurrentHashMap<>();

    /**
     * 表初始化标记。
     */
    private volatile boolean tablesReady;

    private MailEngineStore() {
        MailServerOptions options = MailServerOptions.shared();
        this.engine = createEngine(options);
        this.users = parseUsers(options.getUsersJson());
    }

    private static Engine createEngine(MailServerOptions options) {
        String type = options.getEngineType();
        Engine engine = Engine.create(type);
        if (engine == null && !"memory".equals(type)) {
            LOG.warn("[mail] Engine SPI 未注册类型 {}，回退 memory", type);
            engine = Engine.create("memory");
        }
        if (engine == null) {
            throw new IllegalStateException("未注册任何可用 Engine SPI（memory），请引入 utils-support-datasource-starter");
        }
        String url = options.getJdbcUrl();
        if (url != null && !url.isBlank()) {
            try {
                Method m = engine.getClass().getMethod("addDataSource", String.class, String.class, String.class, String.class);
                m.invoke(engine, "default", url, options.getJdbcUser(), options.getJdbcPassword());
                LOG.info("[mail] engine {} bound to {}", type, url);
            } catch (Throwable e) {
                LOG.warn("[mail] engine {} 无法按 jdbc-url 绑定（{}），继续使用默认数据源", type, e.getMessage());
            }
        }
        return engine;
    }

    private static Map<String, String> parseUsers(String json) {
        Map<String, String> out = new LinkedHashMap<>();
        try {
            List<?> list = Json.fromJson(json, List.class);
            for (Object o : list) {
                if (o instanceof Map<?, ?> m) {
                    String name = str(m.get("name"));
                    String pwd = str(m.get("password"));
                    if (!name.isBlank()) {
                        out.put(name, pwd);
                    }
                }
            }
        } catch (Exception e) {
            LOG.warn("[mail] 解析 mail.server.users 失败：{}", e.getMessage());
        }
        if (out.isEmpty()) {
            out.put("admin", "admin");
        }
        return out;
    }

    /**
     * 进程内共享存储。
     *
     * @return 共享存储实例
     */
    public static MailEngineStore shared() {
        MailEngineStore cur = shared;
        if (cur == null) {
            synchronized (MailEngineStore.class) {
                if (shared == null) {
                    shared = new MailEngineStore();
                }
                cur = shared;
            }
        }
        return cur;
    }

    private void ensureTables() {
        if (tablesReady) {
            return;
        }
        synchronized (this) {
            if (tablesReady) {
                return;
            }
            createQuiet(CREATE_MESSAGE);
            createQuiet(CREATE_FOLDER);
            probe(CREATE_MESSAGE);
            tablesReady = true;
        }
    }

    private void createQuiet(String ddl) {
        try {
            engine.executeSql(ddl);
        } catch (Exception e) {
            // 表可能已存在（持久化引擎跨重启）；由 probe 判定是否真的可用
        }
    }

    private void probe(String ddl) {
        try {
            engine.querySql("SELECT * FROM mail_message WHERE id = -1");
        } catch (Exception e) {
            throw new IllegalStateException("邮件存储表初始化失败（engine="
                    + engine.getClass().getSimpleName() + "）: " + e.getMessage(), e);
        }
    }

    // ==================== Rust 回调（public，供 JNI 调用） ====================

    /**
     * 账号校验（SMTP AUTH / POP3 USER+PASS / IMAP LOGIN）。
     *
     * @param user     用户名
     * @param password 密码
     * @return true 表示通过
     */
    public boolean authUser(String user, String password) {
        if (user == null || password == null) {
            return false;
        }
        String expect = users.get(user);
        return expect != null && constantTimeEquals(expect, password);
    }

    /**
     * 投递 / 追加一封邮件。
     *
     * @param user     收件用户（SMTP 时即 RCPT local-part）
     * @param folder   目标文件夹（SMTP 默认 INBOX）
     * @param metaJson 信封 JSON：{subject, from, to, cc, date, messageId, internalDate(ms)}
     * @param raw      邮件原始字节（RFC822 体）
     * @return 新邮件 id；失败返回 -1
     */
    public synchronized long storeMessage(String user, String folder, String metaJson, byte[] raw) {
        try {
            ensureTables();
            String mailbox = normalizeFolder(folder);
            Map<?, ?> meta = Json.fromJson(metaJson, Map.class);
            String subject = str(meta.get("subject"));
            String from = str(meta.get("from"));
            String to = str(meta.get("to"));
            String cc = str(meta.get("cc"));
            String date = str(meta.get("date"));
            String msgId = str(meta.get("messageId"));
            long internalDate = meta.get("internalDate") instanceof Number n ? n.longValue() : System.currentTimeMillis();
            long id = nextId();
            long uid = nextUid(user, mailbox);
            String raw64 = Base64.getEncoder().encodeToString(raw == null ? new byte[0] : raw);
            int rc = engine.executeSql(
                    "INSERT INTO mail_message (id, uid, user_name, folder, msgid, subject, from_addr, to_addrs, "
                            + "cc_addrs, date_header, internal_date, size, flags, raw_b64) "
                            + "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    id, uid, user, mailbox, msgId, subject, from, to, cc, date, internalDate,
                    (long) raw.length, "", raw64);
            return rc > 0 ? id : -1;
        } catch (Exception e) {
            LOG.warn("[mail] storeMessage 失败：{}", e.getMessage());
            return -1;
        }
    }

    /**
     * 列出用户某文件夹的邮件摘要。
     *
     * @param user   用户名
     * @param folder 文件夹名
     * @return JSON 数组：[{id,uid,size,flags,subject,from,to,date,messageId,internalDate}]
     */
    public String listMessages(String user, String folder) {
        try {
            ensureTables();
            List<Map<String, Object>> all = allMessages();
            List<Map<String, Object>> out = new ArrayList<>();
            for (Map<String, Object> row : all) {
                if (!String.valueOf(row.get("user_name")).equals(user)) {
                    continue;
                }
                if (!String.valueOf(row.get("folder")).equals(normalizeFolder(folder))) {
                    continue;
                }
                Map<String, Object> item = new LinkedHashMap<>();
                item.put("id", row.get("id"));
                item.put("uid", row.get("uid"));
                item.put("size", row.get("size"));
                item.put("flags", str(row.get("flags")));
                item.put("subject", str(row.get("subject")));
                item.put("from", str(row.get("from_addr")));
                item.put("to", str(row.get("to_addrs")));
                item.put("date", str(row.get("date_header")));
                item.put("messageId", str(row.get("msgid")));
                item.put("internalDate", asLong(row.get("internal_date")));
                out.add(item);
            }
            out.sort((a, b) -> Long.compare(asLong(a.get("id")), asLong(b.get("id"))));
            return Json.toJson(out);
        } catch (Exception e) {
            LOG.warn("[mail] listMessages 失败：{}", e.getMessage());
            return "[]";
        }
    }

    /**
     * 取一封邮件的原始字节。
     *
     * @param user   用户名
     * @param folder 文件夹名
     * @param id     邮件 id
     * @return RFC822 字节；不存在返回 null
     */
    public byte[] getRaw(String user, String folder, long id) {
        try {
            ensureTables();
            List<Map<String, Object>> rows = engine.querySql(
                    "SELECT raw_b64 FROM mail_message WHERE id = ?", id);
            for (Map<String, Object> row : rows) {
                String raw64 = str(row.get("raw_b64"));
                if (!raw64.isEmpty()) {
                    return Base64.getDecoder().decode(raw64);
                }
            }
            return null;
        } catch (Exception e) {
            LOG.warn("[mail] getRaw 失败：{}", e.getMessage());
            return null;
        }
    }

    /**
     * 邮件是否存在且属于该用户/文件夹。
     *
     * @param user   用户名
     * @param folder 文件夹名
     * @param id     邮件 id
     * @return true 表示存在
     */
    public boolean exists(String user, String folder, long id) {
        List<Map<String, Object>> rows = allMessages();
        for (Map<String, Object> row : rows) {
            if (asLong(row.get("id")) == id
                    && String.valueOf(row.get("user_name")).equals(user)
                    && String.valueOf(row.get("folder")).equals(normalizeFolder(folder))) {
                return true;
            }
        }
        return false;
    }

    /**
     * 覆盖标志位（IMAP STORE）。
     *
     * @param user   用户名
     * @param folder 文件夹名
     * @param id     邮件 id
     * @param flags  新标志串（逗号分隔，如 {@code \Seen,\Deleted}）
     */
    public synchronized void setFlags(String user, String folder, long id, String flags) {
        try {
            ensureTables();
            engine.executeSql("UPDATE mail_message SET flags = ? WHERE id = ?", normalizeFlags(flags), id);
        } catch (Exception e) {
            LOG.warn("[mail] setFlags 失败：{}", e.getMessage());
        }
    }

    /**
     * 删除一封邮件。
     *
     * @param user   用户名
     * @param folder 文件夹名
     * @param id     邮件 id
     */
    public synchronized void delete(String user, String folder, long id) {
        try {
            ensureTables();
            engine.executeSql("DELETE FROM mail_message WHERE id = ?", id);
        } catch (Exception e) {
            LOG.warn("[mail] delete 失败：{}", e.getMessage());
        }
    }

    /**
     * 清空带 \Deleted 标志的邮件（IMAP EXPUNGE）。
     *
     * @param user   用户名
     * @param folder 文件夹名
     * @return 删除条数
     */
    public synchronized int purgeDeleted(String user, String folder) {
        return deleteWhere(user, folder, true);
    }

    /**
     * 列出用户的全部文件夹。
     *
     * @param user 用户名
     * @return JSON 数组：["INBOX", ...]
     */
    public String listFolders(String user) {
        try {
            ensureTables();
            List<String> folders = new ArrayList<>();
            folders.add("INBOX");
            List<Map<String, Object>> rows = engine.querySql("SELECT user_name, folder FROM mail_folder");
            for (Map<String, Object> row : rows) {
                if (String.valueOf(row.get("user_name")).equals(user)) {
                    String name = str(row.get("folder"));
                    if (!folders.contains(name)) {
                        folders.add(name);
                    }
                }
            }
            return Json.toJson(folders);
        } catch (Exception e) {
            LOG.warn("[mail] listFolders 失败：{}", e.getMessage());
            return "[\"INBOX\"]";
        }
    }

    /**
     * 创建文件夹。
     *
     * @param user   用户名
     * @param folder 文件夹名
     */
    public synchronized void createFolder(String user, String folder) {
        try {
            ensureTables();
            String name = normalizeFolder(folder);
            boolean exists = false;
            for (Map<String, Object> row : engine.querySql("SELECT folder FROM mail_folder")) {
                if (String.valueOf(row.get("user_name")).equals(user) && str(row.get("folder")).equals(name)) {
                    exists = true;
                    break;
                }
            }
            if (!exists) {
                engine.executeSql("INSERT INTO mail_folder (user_name, folder) VALUES (?, ?)", user, name);
            }
        } catch (Exception e) {
            LOG.warn("[mail] createFolder 失败：{}", e.getMessage());
        }
    }

    /**
     * 删除文件夹及其全部邮件。
     *
     * @param user   用户名
     * @param folder 文件夹名
     */
    public synchronized void deleteFolder(String user, String folder) {
        try {
            ensureTables();
            String name = normalizeFolder(folder);
            engine.executeSql("DELETE FROM mail_folder WHERE user_name = ? AND folder = ?", user, name);
            engine.executeSql("DELETE FROM mail_message WHERE user_name = ? AND folder = ?", user, name);
        } catch (Exception e) {
            LOG.warn("[mail] deleteFolder 失败：{}", e.getMessage());
        }
    }

    /**
     * 重命名文件夹（文件夹行 + 邮件行同步更新）。
     *
     * @param user    用户名
     * @param oldName 旧名
     * @param newName 新名
     */
    public synchronized void renameFolder(String user, String oldName, String newName) {
        try {
            ensureTables();
            String from = normalizeFolder(oldName);
            String to = normalizeFolder(newName);
            engine.executeSql("UPDATE mail_folder SET folder = ? WHERE user_name = ? AND folder = ?", to, user, from);
            engine.executeSql("UPDATE mail_message SET folder = ? WHERE user_name = ? AND folder = ?", to, user, from);
        } catch (Exception e) {
            LOG.warn("[mail] renameFolder 失败：{}", e.getMessage());
        }
    }

    // ==================== 内部工具 ====================

    private List<Map<String, Object>> allMessages() {
        try {
            ensureTables();
            return engine.querySql("SELECT * FROM mail_message");
        } catch (Exception e) {
            LOG.warn("[mail] 读取邮件表失败：{}", e.getMessage());
            return List.of();
        }
    }

    private int deleteWhere(String user, String folder, boolean onlyDeleted) {
        List<Map<String, Object>> rows = allMessages();
        int removed = 0;
        for (Map<String, Object> row : rows) {
            if (!String.valueOf(row.get("user_name")).equals(user)) {
                continue;
            }
            if (!String.valueOf(row.get("folder")).equals(normalizeFolder(folder))) {
                continue;
            }
            String flags = str(row.get("flags"));
            if (onlyDeleted && !flags.contains("\\Deleted")) {
                continue;
            }
            long id = asLong(row.get("id"));
            try {
                engine.executeSql("DELETE FROM mail_message WHERE id = ?", id);
                removed++;
            } catch (Exception ignored) {
                // 单条失败不阻塞整体清理
            }
        }
        return removed;
    }

    private long nextId() {
        long max = 0;
        List<Map<String, Object>> rows = allMessages();
        for (Map<String, Object> row : rows) {
            max = Math.max(max, asLong(row.get("id")));
        }
        long cur = idSeq.get();
        if (cur < max) {
            idSeq.compareAndSet(cur, max);
        }
        return idSeq.incrementAndGet();
    }

    private long nextUid(String user, String folder) {
        String key = user + "\u0001" + folder;
        AtomicLong seq = uidSeqs.computeIfAbsent(key, k -> {
            long max = 0;
            for (Map<String, Object> row : allMessages()) {
                if (String.valueOf(row.get("user_name")).equals(user)
                        && String.valueOf(row.get("folder")).equals(folder)) {
                    max = Math.max(max, asLong(row.get("uid")));
                }
            }
            return new AtomicLong(max);
        });
        return seq.incrementAndGet();
    }

    private static String normalizeFolder(String folder) {
        String f = folder == null || folder.isBlank() ? "INBOX" : folder.trim();
        return "INBOX".equalsIgnoreCase(f) ? "INBOX" : f;
    }

    private static String normalizeFlags(String flags) {
        if (flags == null || flags.isBlank()) {
            return "";
        }
        return flags;
    }

    private static String str(Object o) {
        if (o == null) {
            return "";
        }
        return String.valueOf(o);
    }

    private static long asLong(Object o) {
        if (o instanceof Number n) {
            return n.longValue();
        }
        if (o instanceof String s) {
            try {
                return Long.parseLong(s.trim());
            } catch (NumberFormatException ignored) {
                return 0L;
            }
        }
        return 0L;
    }

    private static boolean constantTimeEquals(String a, String b) {
        if (a.length() != b.length()) {
            return false;
        }
        int diff = 0;
        for (int i = 0; i < a.length(); i++) {
            diff |= a.charAt(i) ^ b.charAt(i);
        }
        return diff == 0;
    }
}
