模块：utils-support-native-parent｜仓库：utils-support-native-parent｜路径：utils-support-native-parent｜构建：pom.xml｜最后更新：2026-12-16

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
| 聚合子模块 utils-support-native-metrics | 支持 | 构建清单 modules/workspaces：utils-support-native-metrics |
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

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| 无 | - | - | utils-support-native-parent | 不支持 | 扫描依据：META-INF/extensions 索引 0 条、@Spi 命中 0 处（无 @Spi 登记）、ServiceProvider.of 命中 0 处；本模块无 SPI 提供与消费 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）
- ~~补 GraalVM Native 双形态 Maven 契约（native profile）~~（2026-12-16，证据：根 POM 增自足 `native` profile（默认 `chua.native.skip=true`、`native-maven-plugin` 1.1.1、两处 skip 绑定、`-H:+ReportExceptionStackTraces`）；`mvn -o validate -Pnative` BUILD SUCCESS）

## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：未识别到显式入口类（见 §2 扫描范围）
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 0 个内部模块
- 易踩坑：本仓库为 native 二进制资产仓库，无 Spring Boot 宿主；`native` profile 默认跳过，只有模块声明 `chua.native.mainClass` 且把 `chua.native.skip` 置 `false` 时才会真正调用 native-image。
- 最近一次大任务结论：2026-12-16 补 GraalVM 双形态 Maven 契约（native profile），默认构建不变。
