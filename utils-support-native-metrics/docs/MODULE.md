模块：utils-support-native-metrics｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-metrics｜构建：pom.xml｜最后更新：2026-12-14

## 1. 模块说明

- 一句话定位：系统指标 Rust native 库（utils-support-native-metrics，utils-support-native-parent/utils-support-native-metrics）
- 依赖方向：上游（本模块依赖）／下游（依赖本模块）
- 边界：归属本模块的业务／不归属（见规则.md R1/R2）
- 装配入口：无 Spring 装配入口（纯库；依据：无 AutoConfiguration.imports、无 @SpringBootApplication）
- 协作契约：提供 SPI：无；消费 SPI：无（ServiceProvider.of 命中 0 处）
- 协作契约（与相邻模块）：

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| 公开 API 包 com.chua.nativemetrics.support | 支持 | 源码包 com.chua.nativemetrics.support（2 个 Java 文件）；无端点 |
| Linux / macOS 平台指标采样（`metrics_native`） | 支持 | `src/main/resources/native/{linux-x86_64,darwin-x86_64,darwin-aarch64}/libmetrics_native.{so,dylib}` 已入库；本机为 Windows，未在该两平台实测 |
| **Windows 平台指标采样** | **不支持** | `src/main/resources/native/` 无 `windows-*` 目录；`native-matrix.yml` 有 `exclude: metrics / windows-x86_64` 并注明「Windows 指标已改由 `utils-support-native-sysinformer` 提供，metrics 不再产出 Windows 制品」；本机实测 `available=false` |
| Windows 指标（改由 sysinformer 承接） | 支持（在 sysinformer 内） | `SysInformerSpi.call("system.snapshot"/"disk.io"/"process.list", ...)`，见 `utils-support-native-sysinformer` |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| com.chua.common.support.nativeapi.MetricsNativeSpi | `native` | com.chua.nativemetrics.support.NativeMetricsSpi | utils-support-native-metrics | 支持（Linux/macOS） | 注册在 `META-INF/services/com.chua.common.support.nativeapi.MetricsNativeSpi`（服务索引，非 extensions 索引）；本机 Windows 无产物故 `available=false`，运行时探针实测 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）
- ~~矩阵纠错：Windows 平台归属与 SPI 注册方式~~（2026-12-16，证据：`native-matrix.yml` 的 `exclude: metrics/windows-x86_64` 明文「Windows 指标已改由 `utils-support-native-sysinformer` 提供」；本机运行时探针 `available=false`（无 windows 产物）；SPI 实为 `META-INF/services/com.chua.common.support.nativeapi.MetricsNativeSpi` 服务索引，旧 §3「无 SPI」判定有误，已改正）
- ~~「Windows 指标由 sysinformer 承接」真实数据复核~~（2026-12-16，证据：探针 `MetricsReplacementProbe` **7/7 PASS**——Windows 上 `NativeServices.get(MetricsNativeSpi)==null`（按设计）、`SysInformerSpi.available()=true` 且 `platform=windows`、`call("system.snapshot","{}")` 返回 3529 字符真实快照（`cpu.brand=Intel(R) Core(TM) i5-10400F`、`logical_count=12`、`physical_count=6`、含 `cpu_cores`/`memory`/`host`）、未知 op 返回 `{"ok":false,...,"error":"平台 windows 不支持该操作: unknown.op"}`（不伪造数据）；另 `CpuWindowProbe` 连采 4 次 `usage=64.5→94.0→99.1→97.8`，证明 `cpu.usage` 是窗口平均值而非常量（首次看到 100.0 是机器当时满载））

## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：com.chua.nativemetrics.support
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 1 个内部模块
- 易踩坑：待人工补充：本次为 2026-12-14 自动源码扫描填充（索引/@Spi/端点/依赖/入口），边界判断与坑位需模块 owner 复核
- 2026-12-16 补：① **Windows 上本模块按设计不可用**——`native-matrix.yml` 显式排除 `metrics / windows-x86_64`，Win 的系统指标走 `utils-support-native-sysinformer` 的 `system.snapshot` / `disk.io` / `process.list`；见到 `available=false` 不要当缺陷修；② SPI 注册是 `META-INF/services/com.chua.common.support.nativeapi.MetricsNativeSpi`（服务索引），不是 `META-INF/extensions`，按 extensions 目录扫会误判「无 SPI」；③ 消费方在 `utils-support-metrics-starter`（`MetricsNativeLibrary` → `NativeServices.get(MetricsNativeSpi.class)`），缺失时降级空实现并打 warn，不抛异常。
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
