模块：utils-support-native-parent｜仓库：utils-support-native-parent｜路径：utils-support-native-parent｜构建：pom.xml｜最后更新：2026-12-21

## 1. 模块说明

- 一句话定位：预编译 native 二进制库（Rust cdylib），独立于 Java 代码分发（utils-support-native-parent，utils-support-native-parent）
- 依赖方向：上游（本模块依赖）／下游（依赖本模块）
- 边界：归属本模块的业务／不归属（见规则.md R1/R2）
- 装配入口：无 Spring 装配入口（纯库；依据：无 AutoConfiguration.imports、无 @SpringBootApplication）
- 协作契约：提供 SPI：无；消费 SPI：无（ServiceProvider.of 命中 0 处）
- 协作契约（与相邻模块）：

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| 聚合子模块 utils-support-native-ffmpeg | 支持 | 构建清单 modules/workspaces：utils-support-native-ffmpeg |
| 聚合子模块 utils-support-native-sqlite | 支持 | 构建清单 modules/workspaces：utils-support-native-sqlite |
| 聚合子模块 utils-support-native-datarecovery | 支持 | 构建清单 modules/workspaces：utils-support-native-datarecovery |
| 聚合子模块 utils-support-native-video-processor | 支持 | 构建清单 modules/workspaces：utils-support-native-video-processor |
| 聚合子模块 utils-support-native-filesearch | 支持 | 构建清单 modules/workspaces：utils-support-native-filesearch |
| 聚合子模块 utils-support-native-filesearch-java8 | 支持 | 构建清单 modules/workspaces：utils-support-native-filesearch-java8 |
| 聚合子模块 utils-support-native-filestorage | 支持 | 构建清单 modules/workspaces：utils-support-native-filestorage |
| 聚合子模块 utils-support-native-smb | 支持 | 构建清单 modules/workspaces：utils-support-native-smb |
| 聚合子模块 utils-support-native-video-codec | 支持 | 构建清单 modules/workspaces：utils-support-native-video-codec |
| 聚合子模块 utils-support-native-headless | 支持 | 构建清单 modules/workspaces：utils-support-native-headless |
| 聚合子模块 utils-support-native-cuda | 支持 | 构建清单 modules/workspaces：utils-support-native-cuda |
| 聚合子模块 utils-support-native-nmap | 支持 | 构建清单 modules/workspaces：utils-support-native-nmap |
| 聚合子模块 utils-support-native-sysinformer | 支持 | 构建清单 modules/workspaces：utils-support-native-sysinformer |
| 聚合子模块 utils-support-native-sysinformer-java8 | 支持 | 构建清单 modules/workspaces：utils-support-native-sysinformer-java8 |
| 聚合子模块 utils-support-native-sysinformer-osgi-bundle | 支持 | 构建清单 modules/workspaces：utils-support-native-sysinformer-osgi-bundle |
| 聚合子模块 utils-support-native-needle | 支持 | 构建清单 modules/workspaces：utils-support-native-needle |
| 聚合子模块 utils-support-native-libjpeg-turbo | 支持 | 构建清单 modules/workspaces：utils-support-native-libjpeg-turbo |
| 聚合子模块 utils-support-native-imageopt | 支持 | 构建清单 modules/workspaces：utils-support-native-imageopt |
| 聚合子模块 utils-support-native-rdp | 支持 | 构建清单 modules/workspaces：utils-support-native-rdp |
| 聚合子模块 utils-support-native-papersharp | 支持 | 构建清单 modules/workspaces：utils-support-native-papersharp |
| 聚合子模块 utils-support-native-anydoc | 支持 | 构建清单 modules/workspaces：utils-support-native-anydoc |
| 聚合子模块 utils-support-native-iperf | 支持 | 构建清单 modules/workspaces：utils-support-native-iperf |
| 聚合子模块 utils-support-native-link | 支持 | 构建清单 modules/workspaces：utils-support-native-link（链路层通用对象 + Linux AF_PACKET 原始帧 LinkSocket，Rust JNI）；Java 门户测试 8/8 |
| 聚合子模块 utils-support-native-mail | 支持 | 构建清单 modules/workspaces：utils-support-native-mail（SMTP/POP3/IMAP 邮件服务器，Rust JNI cdylib `rust_mail`，存储经 common `Engine` 契约）|

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| 无 | - | - | utils-support-native-parent | 不支持 | 扫描依据：META-INF/extensions 索引 0 条、@Spi 命中 0 处（无 @Spi 登记）、ServiceProvider.of 命中 0 处；本模块无 SPI 提供与消费 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）
- ~~补 GraalVM Native 双形态 Maven 契约（native profile）~~（2026-12-16，证据：根 POM 增自足 `native` profile（默认 `chua.native.skip=true`、`native-maven-plugin` 1.1.1、两处 skip 绑定、`-H:+ReportExceptionStackTraces`）；`mvn -o validate -Pnative` BUILD SUCCESS）
- ~~链路层通用对象、AR P 预过滤与五平台生产产物~~（2026-12-22，证据：五平台 GitHub Actions run `50962390072`、回填 run `50966836356`，Mac ARM64 邻居表真机冒烟待本轮生产 CI；历史 Java 门户 8/8、Linux root/CAP_NET_RAW 回环 `LIVE_LINK_OK`；旧 `utils-support-native-arp` 删除，根 POM 仅登记 Link 模块）

## 5. 任务：进行中

- 五平台生产产物与 macOS 真机邻居表验证（2026-12-22）：基于当前主线合入回填产物、删除重复 ARP 模块、触发 Mac ARM64 runtime smoke；下一步以主线 GitHub Actions 结果关单。

## 6. 任务：未完成

- 本次主线生产提交后的 `native-link.yml` run 必须五个平台与 macOS neighbor smoke 全部成功；若失败，修复后重跑再关闭 §5。

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：未识别到显式入口类（见 §2 扫描范围）
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 0 个内部模块
- 易踩坑：本仓库为 native 二进制资产仓库，无 Spring Boot 宿主；`native` profile 默认跳过，只有模块声明 `chua.native.mainClass` 且把 `chua.native.skip` 置 `false` 时才会真正调用 native-image。
- 最近一次大任务结论：Link 模块承载唯一 `arp` SPI（删除 `utils-support-native-arp`），raw frame 仅 Linux；邻居表读取 Linux `/proc/net/arp`、Windows `GetIpNetTable`、macOS `sysctl(NET_RT_FLAGS)`；五平台二进制资源合入主线。CI 用 GitHub `ubuntu-22.04` + `cargo-zigbuild 0.19.8` / `ziglang 0.17.1` 交叉构建两种 macOS dylib，Mac ARM64 runner 运行默认网关邻居表 JNI 冒烟；原始帧运行冒烟仍只在 Linux root/CAP_NET_RAW。当前生产交付以主线五平台 workflow 全绿为关单条件。
