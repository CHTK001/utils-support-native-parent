模块：utils-support-native-nmap｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-nmap｜构建：pom.xml｜最后更新：2026-12-14

## 1. 模块说明

- 一句话定位：高性能网络端口扫描库，支持 TCP/UDP 扫描、DNS 解析、服务识别。（utils-support-native-nmap，utils-support-native-parent/utils-support-native-nmap）
- 依赖方向：上游（本模块依赖）／下游（依赖本模块）
- 边界：归属本模块的业务／不归属（见规则.md R1/R2）
- 装配入口：无 Spring 装配入口（纯库；依据：无 AutoConfiguration.imports、无 @SpringBootApplication）
- 协作契约：提供 SPI：无；消费 SPI：无（ServiceProvider.of 命中 0 处）
- 协作契约（与相邻模块）：

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| 公开 API 包 com.chua.nmap.support.bridge | 支持 | 源码包 com.chua.nmap.support.bridge（2 个 Java 文件）；无端点、无 SPI 索引 |
| 公开 API 包 com.chua.nmap.support | 支持 | 源码包 com.chua.nmap.support（2 个 Java 文件）；无端点、无 SPI 索引 |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| 无 | - | - | utils-support-native-nmap | 不支持 | 扫描依据：META-INF/extensions 索引 0 条、@Spi 命中 2 处（无 @Spi 登记）、ServiceProvider.of 命中 0 处；本模块无 SPI 提供与消费 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）

## 5. 任务：进行中

- ~~nmap 端口对应协议（Rust PortScanResult/detectService 透出 service_protocol，Java 两条扫描路径补齐 serviceProtocol）~~（2026-12-15，证据：native-nmap compile EXIT=0（先增量安装 common-starter jar 到本地仓）；common 门户测试 NmapPortProtocolTest 5/5；编码 BOM=0/NOT_UTF8=0/REPLACEMENT_CHAR=0；原生四平台产物需 CI 重编后才带新字段，当前源码已透出、旧产物 Java 侧回落端口推断）
- ~~nmap 端口协议补丁上线 194 monitor（2026-12-16，证据：活动 `D:\monitor\upgrade-20261202\lib` 的 `utils-support-common-starter-4.0.0.51.jar` 含 `PortProtocol` 与 `NmapScanner$PortInfo/ServiceInfo.get|setServiceProtocol`（javap 核实）；`utils-support-native-nmap-4.0.0.43.jar` 已启用，javap 字节码含 `PortProtocol.forPort`/`fromWireName`/`setServiceProtocol` 调用；194 于 08:21 被本机用户重启后 8082 自动回位，`/ms/server/host` HTTP 200；本地与 194 独立探针均 18/18）~~
- ~~nmap 门户 JUnit：契约层 NmapPortProtocolTest 10 例 + 本模块 RustNmapScannerPortalTest 8 例（含异步/进度/网段与 UDP/OS 拒绝契约）~~（2026-12-16，证据：common `mvn -o test -Dtest=NmapPortProtocolTest` → 10 run / 0 fail / 0 error / 0 skipped，与 @Test 10 一致；本模块 `mvn -o -f utils-support-native-nmap/pom.xml test` → 8 run / 0 fail / 0 error / 0 skipped，与 @Test 8 一致；本模块新增 `src/test`（此前只有 `src/smoke`），POM 覆盖 native-parent 的 `maven.test.skip/skipTests=true` 并引入 junit-jupiter-api/engine 6.1.3 + surefire 3.2.5）；测试抓到并修一个真 bug：`expand_cidr` 对 `/32`、`/31` 返回空集（已在 Rust 源码修复并本地 release 构建自测通过，原生库产物仍需 CI 重编回填后合入 `src/main/resources/native`，不得手拷）
- 验证 Rust 字段编译：`cargo check` 与本地 `cargo build --release`（windows-x86_64，1820273 字节，target 目录）均 EXIT=0，`service_protocol` 字段与 CIDR 修复同在该构建内；四平台已提交产物仍为旧构建，Java 已对新字段做了「无字段则端口推断」回落，CI 产物回填后该分支自动生效（2026-12-16）

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：com.chua.nmap.support、com.chua.nmap.support.bridge
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 1 个内部模块
- 易踩坑：待人工补充：本次为 2026-12-14 自动源码扫描填充（索引/@Spi/端点/依赖/入口），边界判断与坑位需模块 owner 复核
- 2026-12-16 补：`scanTcpPorts` 逐端口返回记录（含 `CLOSED`），「是否开放」只看 `ScanResult.getOpenPorts()`/`PortInfo.getState()`，不能用 `getPorts().isEmpty()` 判关闭（门户测试实测修正）；本模块 POM 需自行覆盖 native-parent 的 `maven.test.skip/skipTests=true` 才能跑 JUnit（已加 junit-jupiter-api/engine 6.1.3 test + surefire 3.2.5）；本地仓 `junit-platform-launcher` 的 `_remote.repositories` 指向不掉线仓库时，离线 surefire 会报 `present but unavailable`，删该元数据文件即可；`expand_cidr` 已按前缀分段修：`/31`、`/32` 从基地址起含点对点地址，其它前缀仍排除首末（源码已修，CI 产物仍待回填）。
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
