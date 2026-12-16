模块：utils-support-native-smb｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-smb｜构建：pom.xml｜最后更新：2026-12-14

## 1. 模块说明

- 一句话定位：SMB 服务端 Rust native 库（SMB2/3 协议，基于 smb-server crate），预编译 cdylib（utils-support-native-smb，utils-support-native-parent/utils-support-native-smb）
- 依赖方向：上游（本模块依赖）／下游（依赖本模块）
- 边界：归属本模块的业务／不归属（见规则.md R1/R2）
- 装配入口：无 Spring 装配入口（纯库；依据：无 AutoConfiguration.imports、无 @SpringBootApplication）
- 协作契约：提供 SPI：无；消费 SPI：无（ServiceProvider.of 命中 0 处）
- 协作契约（与相邻模块）：

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| 公开 API 包 com.chua.nativesmb.support | 支持 | 源码包 com.chua.nativesmb.support（2 个 Java 文件）；无端点、无 SPI 索引 |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| 无 | - | - | utils-support-native-smb | 不支持 | 扫描依据：META-INF/extensions 索引 0 条、@Spi 命中 1 处（无 @Spi 登记）、ServiceProvider.of 命中 0 处；本模块无 SPI 提供与消费 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）
- ~~SMB 服务端真实链路验收（FFM 起服 + 真实 SMB2 协商 + 共享列举 + 停服释放；修 listShares 恒空缺陷）~~（2026-12-16，证据：Java 探针 7/7 PASS——native 加载、`start` 返回句柄、127.0.0.1:1445 真实监听、`listShares` 返回 `[probeShare]`、真实发 SMB2 NEGOTIATE 得 `status=0x00000000` 与 `dialect=0x0311`(SMB 3.1.1)、`stop` 后端口释放；crate 自带端到端用例 `integration_localfs`（匿名读）1/1 与 `integration_localfs_write`（匿名写后读回）1/1 均 ok。修复的真缺陷：`smb_server_list_shares` 先把 share 名手动追加 `\0\0` 再 `CString::new`，而 `CString::new` 拒绝内含 NUL → 恒返回 null，Java `listShares` 永远空数组；改为只传 share 名由 CString 补终止符后实测返回 `[probeShare]`）

## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：com.chua.nativesmb.support
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 1 个内部模块
- 易踩坑：待人工补充：本次为 2026-12-14 自动源码扫描填充（索引/@Spi/端点/依赖/入口），边界判断与坑位需模块 owner 复核
- 2026-12-16 补（SMB 真实链路）：① `smb_server_start` 是**异步 spawn**（tokio），句柄返回时端口可能尚未 bind，调用方/探针必须先轮询端口可连再发协议；② FFM 加载需 `--enable-native-access=ALL-UNNAMED`（只加在 `java` 侧，`javac` 不接受该参数）；③ Windows SMB 客户端（`net use`）只连 445，**非 445 端口无法用 UNC 验证**，非 445 场景要用真实 SMB2 报文（NEGOTIATE）断言或以 crate 自带 client 用例为准；④ NEGOTIATE 请求体 `StructureSize=36` 必须含 `ClientStartTime` 8 字节，否则回 `0xC00000BB`(NOT_SUPPORTED)；⑤ 响应去掉 4 字节 NetBIOS 头后：`body@64=StructureSize(65)`、`@66` 另有 u16、`DialectRevision@68`；⑥ `local-smb` crate 146 个单测中 2 个既有失败（`nt_status_table_matches_spec` 0xC00000F4 vs 0xC00000CF、`unlink_file_then_nonempty_dir_errors`），与本模块 FFI 改动无关，未修；⑦ crate 测试在 Windows 需把 `TEMP/TMP` 指向可写目录，否则 `tempdir` 报 PermissionDenied 假失败。
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
