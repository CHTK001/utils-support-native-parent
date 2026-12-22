package com.chua.mail.support.server;

import com.chua.common.support.lang.json.Json;

import java.util.Map;

/**
 * 邮件服务器运行期配置（系统属性驱动，进程内共享）。
 *
 * <p>同一 JVM 内 SMTP / POP3 / IMAP 三个 {@code Server} 实例共享同一份上下文：
 * 域、问候语、账号与存储引擎都由本类解析一次后复用，保证三个协议操作同一个邮箱。</p>
 *
 * <p>配置项（全部可选）：</p>
 * <ul>
 *   <li>{@code mail.server.domain} — 服务器域名（默认 {@code localhost}）</li>
 *   <li>{@code mail.server.greeting} — 连接问候语（默认 {@code CHUA Mail Server}）</li>
 *   <li>{@code mail.server.timeout-secs} — 会话空闲超时秒数（默认 {@code 300}）</li>
 *   <li>{@code mail.server.max-message-size} — 单封邮件上限字节（默认 {@code 26214400}=25MiB）</li>
 *   <li>{@code mail.server.engine} — 存储 Engine SPI 类型（默认 {@code memory}，可选 {@code file}，
 *       宿主装配 h2/sqlite 等引擎时可选对应类型并配 {@code mail.server.jdbc-url}）</li>
 *   <li>{@code mail.server.jdbc-url} / {@code mail.server.jdbc-user} / {@code mail.server.jdbc-password} —
 *       持久化引擎的 JDBC 连接（可选）</li>
 *   <li>{@code mail.server.users} — 账号 JSON 数组 {@code [{"name":"a","password":"b"}]}；
 *       缺省单个 {@code admin} 账号</li>
 * </ul>
 *
 * @author CH
 * @since 4.0.0.43
 */
public final class MailServerOptions {

    /**
     * 默认域名
     */
    static final String DEFAULT_DOMAIN = "localhost";

    /**
     * 默认问候语
     */
    static final String DEFAULT_GREETING = "CHUA Mail Server";

    /**
     * 默认空闲超时（秒）
     */
    static final int DEFAULT_TIMEOUT_SECS = 300;

    /**
     * 默认单封邮件上限（字节）
     */
    static final long DEFAULT_MAX_MESSAGE_SIZE = 26214400L;

    /**
     * 默认存储引擎 SPI 类型
     */
    static final String DEFAULT_ENGINE = "memory";

    private static volatile MailServerOptions shared;

    private final String domain;
    private final String greeting;
    private final int timeoutSecs;
    private final long maxMessageSize;
    private final String engineType;
    private final String jdbcUrl;
    private final String jdbcUser;
    private final String jdbcPassword;
    private final String usersJson;

    private MailServerOptions() {
        this.domain = prop("mail.server.domain", DEFAULT_DOMAIN);
        this.greeting = prop("mail.server.greeting", DEFAULT_GREETING);
        this.timeoutSecs = Integer.parseInt(prop("mail.server.timeout-secs", Integer.toString(DEFAULT_TIMEOUT_SECS)));
        this.maxMessageSize = Long.parseLong(prop("mail.server.max-message-size", Long.toString(DEFAULT_MAX_MESSAGE_SIZE)));
        this.engineType = prop("mail.server.engine", DEFAULT_ENGINE);
        this.jdbcUrl = prop("mail.server.jdbc-url", "");
        this.jdbcUser = System.getProperty("mail.server.jdbc-user", "");
        this.jdbcPassword = System.getProperty("mail.server.jdbc-password", "");
        this.usersJson = prop("mail.server.users",
                Json.toJson(java.util.List.of(java.util.Map.of("name", "admin", "password", "admin"))));
    }

    private static String prop(String key, String def) {
        String v = System.getProperty(key);
        return (v == null || v.isBlank()) ? def : v.trim();
    }

    /**
     * 进程内共享上下文。
     *
     * @return 共享配置实例
     */
    public static MailServerOptions shared() {
        MailServerOptions cur = shared;
        if (cur == null) {
            synchronized (MailServerOptions.class) {
                if (shared == null) {
                    shared = new MailServerOptions();
                }
                cur = shared;
            }
        }
        return cur;
    }

    /**
     * 传给 Rust 侧的协议无关配置 JSON。
     *
     * @return JSON 字符串
     */
    public String toConfigJson() {
        return Json.toJson(Map.of(
                "domain", domain,
                "greeting", greeting,
                "timeoutSecs", timeoutSecs,
                "maxMessageSize", maxMessageSize
        ));
    }

    /**
     * 域名。
     *
     * @return 域名
     */
    public String getDomain() {
        return domain;
    }

    /**
     * 问候语。
     *
     * @return 问候语
     */
    public String getGreeting() {
        return greeting;
    }

    /**
     * 会话空闲超时（秒）。
     *
     * @return 秒数
     */
    public int getTimeoutSecs() {
        return timeoutSecs;
    }

    /**
     * 单封邮件上限（字节）。
     *
     * @return 字节数
     */
    public long getMaxMessageSize() {
        return maxMessageSize;
    }

    /**
     * 存储 Engine SPI 类型。
     *
     * @return 类型
     */
    public String getEngineType() {
        return engineType;
    }

    /**
     * 持久化引擎 JDBC URL（可为空）。
     *
     * @return URL
     */
    public String getJdbcUrl() {
        return jdbcUrl;
    }

    /**
     * 持久化引擎 JDBC 用户名。
     *
     * @return 用户名
     */
    public String getJdbcUser() {
        return jdbcUser;
    }

    /**
     * 持久化引擎 JDBC 密码。
     *
     * @return 密码
     */
    public String getJdbcPassword() {
        return jdbcPassword;
    }

    /**
     * 账号 JSON 数组原文。
     *
     * @return JSON
     */
    public String getUsersJson() {
        return usersJson;
    }
}
