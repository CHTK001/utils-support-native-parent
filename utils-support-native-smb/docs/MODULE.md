模块：utils-support-native-smb｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-smb｜构建：pom.xml｜最后更新：2026-12-21

## 1. 模块说明

- 一句话定位：SMB2/3 能力模块 = Rust 服务端 native 库（smb-server crate，预编译 cdylib）+ 纯 Java 客户端（smbj）+ FileStorage SPI 适配（utils-support-native-smb，utils-support-native-parent/utils-support-native-smb）
- 依赖方向：上游 `utils-support-common-starter`（Client / AbstractServer / FileStorage 契约）、`com.hierynomus:smbj`（纯 Java SMB 客户端）、lombok（provided）／下游：依赖本模块获取 SMB 服务端、客户端或 `FileStorage` 实现的宿主
- 边界：归属本模块的是 **SMB 能力族**（服务端 native 实现 + 其 Java 生命周期门面 + 纯 Java 客户端 + 存储 SPI 适配）。不归属：`utils-support-network-parent` 已不再有 SMB 模块（`utils-support-smb-starter` 已于 2026-12-21 整体并入本模块并删除）
- 装配入口：SPI 索引 `META-INF/extensions/com.chua.common.support.storage.FileStorage` → `smb=com.chua.smb.storage.SmbFileStorage`；`META-INF/services/com.chua.common.support.nativeapi.SmbServerSpi` → `NativeSmbServerSpi`；无 Spring 装配入口（纯库）
- 协作契约：提供 SPI：`FileStorage`（别名 `smb`）、`SmbServerSpi`（JDK ServiceLoader）；消费 SPI：无
- 协作契约（与相邻模块）：上层经 `FileStorage.createStorage("smb", setting)` 或 `ServiceProvider.of(FileStorage.class).getExtension("smb")` 取用，**不要直接 new `SmbFileStorage`**；服务端经 `SmbServer.builder()` 使用，底层 FFM 绑定由 `RustSmbServerBridge` 承担

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| SMB 服务端（Rust native，SMB2/3） | 支持 | `com.chua.smb.server.SmbServer`（extends `AbstractServer`，`getProtocolType()=SMB`）→ `com.chua.nativesmb.support.RustSmbServerBridge`（FFM）→ `src/main/resources/native/<平台>/`；真实链路验收见 §4（SMB 2 协商得 dialect 0x0311） |
| SMB 客户端（纯 Java，smbj） | 支持 | `com.chua.smb.client.SmbClient implements network.client.Client`：`create(uri)` / `connect()` / `login()` / `openShare()` / `cd` / `upload` / `download` / `listFiles` / `mkdir` / `delete` / `close`；无 native 依赖 |
| 文件存储 SPI（`FileStorage` 别名 `smb`） | 支持 | `com.chua.smb.storage.SmbFileStorage`（`@Spi("smb")` extends `AbstractFileStorage`）：put/get/delete/exist/list；索引 `META-INF/extensions/com.chua.common.support.storage.FileStorage` |
| SMB3 传输加密 | 不支持 | `SmbServer.doStart()` 显式 `rejectStreamEncryption`，未暴露 SMB3 加密协商；需要加密走 VPN 或下层隧道 |
| SMB 客户端 URI 凭据含保留字符（`@` `:`） | 降级 | `SmbFileStorage` 构造期快速失败并给出可读原因，不拼出错误连接串 |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| `com.chua.common.support.storage.FileStorage` | smb | `com.chua.smb.storage.SmbFileStorage` | utils-support-native-smb | 支持 | `@Spi("smb")` + 索引 `META-INF/extensions/com.chua.common.support.storage.FileStorage` |
| `com.chua.common.support.nativeapi.SmbServerSpi` | native | `com.chua.nativesmb.support.NativeSmbServerSpi` | utils-support-native-smb | 支持 | `@Spi("native")` + 索引 `META-INF/services/com.chua.common.support.nativeapi.SmbServerSpi`；`NativeServices.require(SmbServerSpi.class, ...)` 经 `ServiceLoaderServiceResolver` 发现 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）
- ~~SMB 服务端真实链路验收（FFM 起服 + 真实 SMB2 协商 + 共享列举 + 停服释放；修 listShares 恒空缺陷）~~（2026-12-16，证据：Java 探针 7/7 PASS——native 加载、`start` 返回句柄、127.0.0.1:1445 真实监听、`listShares` 返回 `[probeShare]`、真实发 SMB2 NEGOTIATE 得 `status=0x00000000` 与 `dialect=0x0311`(SMB 3.1.1)、`stop` 后端口释放；crate 自带端到端用例 `integration_localfs`（匿名读）1/1 与 `integration_localfs_write`（匿名写后读回）1/1 均 ok。修复的真缺陷：`smb_server_list_shares` 先把 share 名手动追加 `\0\0` 再 `CString::new`，而 `CString::new` 拒绝内含 NUL → 恒返回 null，Java `listShares` 永远空数组；改为只传 share 名由 CString 补终止符后实测返回 `[probeShare]`）

## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- **2026-12-21：`utils-support-smb-starter` 整体并入本模块，该模块已删除（不要再建）**。迁入的是 `com.chua.smb.client.SmbClient`（430 行，纯 Java smbj 客户端）、`com.chua.smb.server.SmbServer`（247 行，`AbstractServer` 生命周期门面）、`com.chua.smb.storage.SmbFileStorage`（292 行，`@Spi("smb")`）、以及它的 `FileStorage` 索引；原 `com.chua.smb.server.RustSmbServerBridge`（42 行门面）**没有迁入**——native 侧本来就有实现版 `com.chua.nativesmb.support.RustSmbServerBridge`，两份重名会互相遮蔽，`SmbServer` 已改为 `import com.chua.nativesmb.support.RustSmbServerBridge`。包名 `com.chua.smb.*` 保持不变（上层不用改 import，只改 Maven 坐标）。
- **为什么合并而不是保留两个模块**：SMB 是一个能力族，服务端（Rust native）、客户端（smbj）、存储 SPI 三者必须同版本演进；拆在两仓两模块会出现「客户端 jar 版本与新 native 版本不匹配」且难以追溯。合并后一个坐标 `com.chua:utils-support-native-smb` 覆盖三种用法。
- **`smbj` 依赖随迁入本模块**：`com.hierynomus:smbj:0.14.0`（属性 `smb.jna.version` 从 network-parent 挪到本模块），服务端不使用它，只在客户端与 `SmbFileStorage` 路径上生效。**本仓 AGENTS.md 的红线只约束「后端仓不得依赖 native 制品」，native 仓内引入纯 Java 三方库是允许的**（本模块还引入 lombok）。
- **SPI 两套索引并存是对的**：`FileStorage` 用本仓统一的 `META-INF/extensions/` + `@Spi("smb")`；`SmbServerSpi` 用 `META-INF/services/`（JDK ServiceLoader），因为 `NativeServices.require` 底层 `DefaultServiceProvider` 同时注册了 `CustomServiceResolver` 与 `ServiceLoaderServiceResolver`，两者都能被发现——**不要把 services 索引改写成 extensions，也不要以为 services 索引无效**。
- 关键类/入口：`com.chua.smb.server.SmbServer`（服务端）／`com.chua.smb.client.SmbClient`（客户端）／`com.chua.smb.storage.SmbFileStorage`（SPI）／`com.chua.nativesmb.support.RustSmbServerBridge`（FFM）
- 当前有效口径：SPI 口径：ServiceProvider + `META-INF/extensions` 索引 + `@Spi`，名称规范化大写（全局 §SPI 口径）；`NativeSmbServerSpi` 走 `META-INF/services`
- 易踩坑：`SmbClient.connect()` 只建传输连接，必须再 `login()` + `openShare()` 才能收发文件（`checkShare()` 会抛「请先 openShare()」）；`SmbFileStorage` 的 endpoint/bucket/accessKeyId/accessKeySecret 分别映射到 host/share 用户名/密码，凭据含 `@` 或 `:` 会在构造期快速失败
- 2026-12-16 补（SMB 真实链路）：① `smb_server_start` 是**异步 spawn**（tokio），句柄返回时端口可能尚未 bind，调用方/探针必须先轮询端口可连再发协议；② FFM 加载需 `--enable-native-access=ALL-UNNAMED`（只加在 `java` 侧，`javac` 不接受该参数）；③ Windows SMB 客户端（`net use`）只连 445，**非 445 端口无法用 UNC 验证**，非 445 场景要用真实 SMB2 报文（NEGOTIATE）断言或以 crate 自带 client 用例为准；④ NEGOTIATE 请求体 `StructureSize=36` 必须含 `ClientStartTime` 8 字节，否则回 `0xC00000BB`(NOT_SUPPORTED)；⑤ 响应去掉 4 字节 NetBIOS 头后：`body@64=StructureSize(65)`、`@66` 另有 u16、`DialectRevision@68`；⑥ `local-smb` crate 146 个单测中 2 个既有失败（`nt_status_table_matches_spec` 0xC00000F4 vs 0xC00000CF、`unlink_file_then_nonempty_dir_errors`），与本模块 FFI 改动无关，未修；⑦ crate 测试在 Windows 需把 `TEMP/TMP` 指向可写目录，否则 `tempdir` 报 PermissionDenied 假失败。
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
