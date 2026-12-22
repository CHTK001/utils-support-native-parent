模块：utils-support-native-mail｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-mail｜构建：pom.xml｜最后更新：2026-12-22

## 1. 模块说明

- 一句话定位：common 的 `Server`（`com.chua.common.support.network.server.Server`）门户的 **native 实现**——SMTP / POP3 / IMAP 三个邮件线协议服务器（Rust cdylib `rust_mail`，JNI），线协议与连接状态机全在 Rust 侧，邮件存取与账号校验经 Java 侧 `MailEngineStore`（common-starter `Engine` 落库）向上回调。
- 依赖方向：上游 `utils-support-common-starter`（`Server` 门户 / `AbstractServer` 生命周期 / `Engine` 契约 / `NativeLoader` / `NativeUtils`）、`utils-support-datasource-starter`（Engine SPI 内置实现 `memory` / `file`）；下游无模块 POM 声明依赖，可由部署侧按坐标直接引用
- 边界：只做「邮件线协议 + 服务器生命周期」的原生实现；业务规则（账号体系、投递策略、配额、过滤）不在此实现——账号来自 `MailServerOptions` 配置，存储经 `Engine` 契约，不在本模块自建持久层。三个协议共享同 `MailEngineStore.shared()` 实例（同一邮箱）。
- 装配入口：无 Spring 装配；`Server.builder().type("smtp"|"pop3"|"imap")...build().start()` 经 `ServiceProvider.of(Server.class).getNewExtension(type, ServerSetting)` 命中本模块实现（索引 `META-INF/extensions/com.chua.common.support.network.server.Server`）；JNI 桥为 `RustMailBridge`。
- 协作契约：`META-INF/extensions/com.chua.common.support.network.server.Server`（`smtp=com.chua.mail.support.server.SmtpServer`、`pop3=...Pop3Server`、`imap=...ImapServer`）；调用方只依赖 common 门户，不 import 本模块实现类。

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| SMTP 服务器（EHLO/HELO、AUTH PLAIN/LOGIN、MAIL/RCPT/DATA dot 透明、RSET/NOOP/VRFY/QUIT） | 支持 | `src/main/rust/src/smtp.rs`；DATA 完成后逐 RCPT local-part 投递 INBOX |
| POP3 服务器（USER/PASS、STAT/LIST/UIDL、RETR、TOP、DELE（QUIT 提交/RSET 撤销）、NOOP、QUIT、CAPA） | 支持 | `src/main/rust/src/pop3.rs`；删除在 QUIT 时落库 |
| IMAP4rev1 服务器（LOGIN/AUTHENTICATE PLAIN、CAPABILITY、SELECT/EXAMINE、CREATE/DELETE/RENAME、LIST/LSUB、STATUS、FETCH/UID FETCH、STORE/UID STORE、SEARCH/UID SEARCH、COPY/UID COPY、APPEND、EXPUNGE、CLOSE、NOOP、LOGOUT） | 支持 | `src/main/rust/src/imap.rs`；FETCH 覆盖 FLAGS/INTERNALDATE/RFC822.SIZE/ENVELOPE/UID/BODY\[...\]/RFC822(/HEADER/TEXT) |
| 共享存储：SMTP 投递 → POP3/IMAP 同邮箱可见 | 支持 | `MailEngineStore.shared()` 单例；三个协议服务器都持同一 store 句柄（Rust `ServerEntry` 的 `store` JNI 全局引用） |
| 存储可插拔 Engine（默认 `memory`；`mail.server.engine` + `mail.server.jdbc-url` 可换 file/h2/sqlite 等） | 支持 | `MailEngineStore.createEngine`：`Engine.create(type)`，JDBC URL 存在时反射 `addDataSource`，失败回退内存 |
| Windows `rust_mail.dll` 预编译产物 | 支持 | `src/main/resources/native/windows-x86_64/rust_mail.dll`（458752 字节，release cdylib） |
| Linux x86_64 原生库 + 门户测试 | 支持 | 2026-12-22 容器 `mvn-build`（Ubuntu 26.04 / JDK 25 / rustc 1.93.1）`cargo build --release --offline` 产出 `librust_mail.so`（ELF 64-bit x86-64、537248 字节、9 个 JNI 导出），`mvn test` 5/5（`Tests run: 5, Failures: 0, Errors: 0, Skipped: 0`）；已入库 `src/main/resources/native/linux-x86_64/librust_mail.so` |
| darwin-x86_64 `librust_mail.dylib` 预编译产物 | 支持 | 2026-12-22 容器内 `cargo zigbuild --release --target x86_64-apple-darwin`（zig 0.14.1 + cargo-zigbuild 0.19.8）产出 `Mach-O 64-bit x86_64 dynamically linked shared library`，461472 字节、9 个 JNI `_Java_com_chua_mail_support_bridge_RustMailBridge_*` 符号；已入库 `src/main/resources/native/darwin-x86_64/librust_mail.dylib`。**未在本机/CI 上 dlopen 运行**（Windows 主机无 Mach-O 加载器） |
| darwin-aarch64 `librust_mail.dylib` 预编译产物 | 支持 | 2026-12-22 同容器 `--target aarch64-apple-darwin` 产出 `Mach-O 64-bit arm64 dynamically linked shared library`，435856 字节、9 个 JNI 符号；已入库 `src/main/resources/native/darwin-aarch64/librust_mail.dylib`。同上未 dlopen 运行 |
| Linux aarch64 原生库 | 未实测 | 交叉 `cargo check --target aarch64-unknown-linux-gnu` EXIT=0 / 0 warning；`cargo zigbuild` 链接失败（zig 的 lld 不接受 rustc 传的 `--fix-cortex-a53-843419`），改用 `gcc-aarch64-linux-gnu` 交叉编译时 apt 拉包超时未完成。**仓库按策略只有四个平台目录，本仓不收录 linux-aarch64**，该目标仅作源码可编译性验证 |
| TLS/STARTTLS | 不支持 | 线协议仅明文；`STARTTLS` 回 `NO TLS not available`，本模块不做加密传输（设计排除） |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| `com.chua.common.support.network.server.Server`（门户实现提供） | `smtp` / `smtp-server` | `com.chua.mail.support.server.SmtpServer` | utils-support-native-mail | 支持 | `@Spi({"smtp","smtp-server"})` + `src/main/resources/META-INF/extensions/com.chua.common.support.network.server.Server`；`Server.builder().type("smtp")` 门户取用 |
| `com.chua.common.support.network.server.Server`（门户实现提供） | `pop3` / `pop3-server` | `com.chua.mail.support.server.Pop3Server` | utils-support-native-mail | 支持 | `@Spi({"pop3","pop3-server"})` + 同一索引 `pop3=` 行 |
| `com.chua.common.support.network.server.Server`（门户实现提供） | `imap` / `imap-server` | `com.chua.mail.support.server.ImapServer` | utils-support-native-mail | 支持 | `@Spi({"imap","imap-server"})` + 同一索引 `imap=` 行 |
| `Engine`（消费） | `memory` / `file` 等 | 通用 | utils-support-datasource-starter | 支持 | `MailEngineStore` 经 `Engine.create(type)` 取用；本模块不持有实现 |

## 4. 任务：已完成

- ~~新建 `utils-support-native-mail`~~（2026-12-22，证据：`cargo build --release` EXIT=0（0 warning）；`mvn -o -q compile -pl utils-support-native-mail -DskipTests` EXIT=0；门户测试 `MailServerPortalTest` 5/5（`Tests run: 5, Failures: 0, Errors: 0, Skipped: 0`，真实 Socket 线协议：SPI 注册 3 协议、SMTP AUTH 错密码被拒 535、SMTP 投递→POP3 读同邮箱、IMAP LOGIN/SELECT/FETCH/CREATE/STATUS、POP3 DELE/RSET/QUIT 提交删除后 IMAP 见 0 封））

## 5. 任务：进行中

- 多平台原生库构建收口（2026-12-22 开始）：Windows / Linux x86_64 / darwin-x86_64 / darwin-aarch64 四份产物已齐并入库（前三者真实运行测试 5/5、darwin 双架构为 zig 交叉构建 + 符号/架构断言）；剩余：`native-mail.yml` CI 工作流首次在 GitHub 上跑通并回填。阻塞项：无本机阻塞，CI 需推远端后由 runner 执行。

## 6. 任务：未完成

- GitHub Actions 工作流 `native-mail.yml` 已写入（2026-12-22，四腿：windows-2022 MSVC、ubuntu-22.04 gnu、ubuntu-22.04 + `cargo-zigbuild` 分别构建 darwin-x86_64 / darwin-aarch64；每腿 file 架构断言 + JNI 导出符号断言 + 产物上传 + `collect` 回填 `build/mail-native-artifacts` 分支），**尚未在 GitHub 实际运行验证**（本机未推远端触发）。
- Linux aarch64 不入四平台范围（`native-mail.yml` 不设该腿，见 §2）。darwin 两份 dylib 未经真实 macOS 加载运行（仅交叉构建 + `file`/符号断言）。
- 真实浏览器/客户端（如 Outlook/Thunderbird）互操作验收未做，线协议只经本模块门户 Socket 探针验证。

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：`com.chua.mail.support.bridge.RustMailBridge`（JNI 声明：`open(protocol, configJson, store)→handle`、`start(handle,host,port)`、`stop`、`isRunning`、`getPort`、`getActiveConnections`、`close`；`NativeLoader.of("rust_mail")` 加载，失败 warn + `isLoaded()=false` 降级）；`MailServerOptions.shared()`（系统属性 `mail.server.domain/greeting/timeout-secs/max-message-size/engine/jdbc-url/users`）；`MailEngineStore.shared()`（`authUser/storeMessage/listMessages/getRaw/exists/setFlags/delete/purgeDeleted/listFolders/createFolder/deleteFolder/renameFolder`，供 Rust JNI 回调）；`AbstractMailServer`（`mailProtocol()`/`mailProtocolName()` 抽象，`doStart`=open+start、`doStop`=stop、`getPort` 回读 Rust 实际端口）。
- 当前有效口径：协议代码 SMTP=1/POP3=2/IMAP=3；三协议共享 `MailEngineStore.shared()`，SMTP DATA 按 RCPT local-part 大写不敏感转小写后投递；账号缺省 `admin/admin`，`mail.server.users` 传 JSON 数组覆盖；Engine 默认 `memory`（`CREATE TABLE` 由 `createQuiet` 静默吞掉、probe 用空表 SELECT 判定可用，内存引擎首次 INSERT 自动建表）。
- 易踩坑：① jni 0.21 中 `jbyte`=`i8`，`set_byte_array_region`/`get_byte_array_region` 需要 `&[i8]` 转换（`to_jbytes`/`to_ubytes`），Java `[B` 与 `i8` 一一对应；② `call_method` 需 `&mut JNIEnv`（`with_env` 传可变引用），`ret.z()` 直接回 `bool`（不要 `!=0`）、`JString←JObject` 用 `String::from(JavaStr)`；③ 回调闭包里 `get_string().map(|x| x.into())` 会因目标类型推断成 `str` 报 unsized——必须 `String::from(x)`；④ Rust `format!` 的格式串不能用 `+` 拼接常量；⑤ `TcpListener::bind((host, 0))` 回写实际端口用 `local_addr().port()`。⑥ **内存引擎不支持 `CREATE TABLE`**（`MemorySqlParser.parseDml` 只认 INSERT/UPDATE/DELETE），建表 DDL 必须吞异常 + 用空表 SELECT 探活，不能假设 DDL 一定成功。⑦ `AbstractServer.start()` 是 `final synchronized`，`doStart` 里 `native` 不可用要抛 `RuntimeException`/`IOException`（`PortBindRetry` 会包 BindException 重试）。⑧ **Windows `accept()` 出来的连接会继承监听器的非阻塞模式**：监听器 `set_nonblocking(true)` 后，接受的 `conn` 必须 `conn.set_nonblocking(false)`，否则协议读立刻拿到 `WSAEWOULDBLOCK(10035)` 被当作 EOF——这是「问候语发出后连接立即被关」的真因（2026-12-22 实测）；⑨ **不要在 accept 循环里每轮 `TcpListener::try_clone()`**：Windows 上克隆句柄的阻塞模式不随原监听器继承，`accept()` 永久阻塞 → `stop()` 的 `thread::join()` 死锁（实测 `RustMailBridge.stop(Native Method)` 挂死）；正确做法是把监听器 move 进 accept 线程、保留 nonblocking + 50ms 轮询 `stop` 标志；⑩ **AUTH 机制名大小写不敏感但 base64 载荷大小写敏感**：不能把整段 `rest` 转大写再取载荷（会毁掉 base64，明文 AUTH PLAIN 恒 535），必须只对机制名转大写。
- 最近一次大任务结论：2026-12-22 完成 `utils-support-native-mail`（Rust `rust_mail` cdylib + Java `Server` SPI 实现三件套 + `Engine` 存储桥）：窗口 DLL `cargo build --release` 0 warning、`mvn -o -q compile` EXIT=0、门户测试 `MailServerPortalTest` 5/5 通过；已修三处真实缺陷（Windows accept 非阻塞继承、accept 循环 try_clone 死锁、AUTH PLAIN 载荷被 upper 化）。**跨平台测试与产物（2026-12-22）**：Windows x86_64 与 Linux x86_64 双平台 `MailServerPortalTest` 均 5/5 通过（Linux 在 `192.168.200.200` 的 `mvn-build` 容器里真实构建 `librust_mail.so` 后跑 JVM 测试，产物 537248 B 已入库 `native/linux-x86_64/`）；darwin 双架构在容器内用 `cargo zigbuild`（zig 0.14.1 + cargo-zigbuild 0.19.8）产出 `librust_mail.dylib`（x86_64 461472 B / arm64 435856 B，各 9 个 JNI `_Java_..._RustMailBridge_*` 符号），已入库 `src/main/resources/native/{darwin-x86_64,darwin-aarch64}/`，但无 macOS 主机可 dlopen，运行验证未做；`aarch64-unknown-linux-gnu` 交叉 `cargo check` 通过，链接因 zig lld 不认 `--fix-cortex-a53-843419` 且 apt 交叉 gcc 超时未成，按四平台策略仓库本就不收录 linux-aarch64。CI 工作流 `.github/workflows/native-mail.yml` 已建（file 架构断言 + JNI 导出符号整 token 断言 + 四平台回填分支），尚未在 GitHub 实跑。**产物加载口径**：`NativeLoader.of("rust_mail")` 按当前平台标签到 `native/<platform>/` 取 `rust_mail.dll` / `librust_mail.so` / `librust_mail.dylib`。
