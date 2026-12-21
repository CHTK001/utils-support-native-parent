模块：utils-support-native-sysinformer｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-sysinformer｜构建：pom.xml｜最后更新：2026-12-14

## 1. 模块说明

- 一句话定位：System Informer 能力的跨平台可移植子集：系统与进程内省、按需深度查询、事件驱动通知。
        四平台（windows-x86_64 / linux-x86_64 / darwin-x86_64 / darwin-aarch64）原生动态库 + Java FFM 绑定。（utils-support-native-sysinformer，utils-support-native-parent/utils-support-native-sysinformer）
- 依赖方向：上游（本模块依赖）／下游（依赖本模块）
- 边界：归属本模块的业务／不归属（见规则.md R1/R2）
- 装配入口：SPI 索引 META-INF/extensions 提供 1 个接口、1 条实现登记
- 协作契约：提供 SPI：com.chua.common.support.nativeapi.SysInformerSpi；消费 SPI：无（ServiceProvider.of 命中 0 处）
- 协作契约（与相邻模块）：

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| SPI 实现组 com.chua.common.support.nativeapi.SysInformerSpi（1 个实现） | 支持 | META-INF/extensions/com.chua.common.support.nativeapi.SysInformerSpi 索引（实现明细见 §3） |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| com.chua.common.support.nativeapi.SysInformerSpi | sysinformer | com.chua.nativesysinformer.support.SysInformerSpiImpl | utils-support-native-sysinformer | 支持 | META-INF/extensions/com.chua.common.support.nativeapi.SysInformerSpi 索引登记；本模块源码含实现类 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）
- ~~新增 `perf.snapshot` op（主机性能扩展快照，三平台：Windows/Linux/macOS，2026-12-21）~~：`lib.rs` 注册 `perf.snapshot` 分发到 `perf_platform::collect()`（`perf_windows.rs` / `perf_linux.rs` / `perf_macos.rs` 按目标平台单文件编译）；公共模型与 `smartctl -j` 合并、网卡吞吐工具在 `perf.rs`（字段与 `PerfSnapshotVO` 同名 camelCase）；`Cargo.toml` 新增 `[target.'cfg(target_os = "macos")'.dependencies] plist = "1.10"`（解析 `diskutil` / `ioreg` plist）；顺带补齐 `platform_macos.rs` 的 `ActionKind::EmptyWorkingSet / EmptySystemWorkingSets` 分支（原 macOS 目标编译失败的非穷尽 match）。验证：`cargo check --target x86_64-pc-windows-gnu / x86_64-unknown-linux-gnu / x86_64-apple-darwin / aarch64-apple-darwin` 全部 EXIT=0；Windows 本机 `cargo build --release --target x86_64-pc-windows-gnu` 出 DLL 后用 Java FFM 实测（`temp/perf-linux-200`、`temp/perf-java-probe`）：CPU 微码 0xEA / 温度 27.9°C / 上限 105.1°C / 电压 0.8V / 指令集 50 项、内存已压缩/硬件保留、磁盘 `PhysicalDrive0` GPT + `[C:, D:, E:]` + 吞吐、GPU NVIDIA 占用/温度/风扇/11 引擎（`powerW` 为该卡 `[N/A]`）；Linux/macOS 仅静态 `cargo check`，未在真机运行该 Rust 实现（Linux 远程仍用已验证的 shell 探针）。**待办**：按 CI 流程重建四平台产物回填 `src/main/resources/native/` 后 `perf.snapshot` 才随 jar 生效（未回填前调用回 `ok=false`，门户回落脚本采集）。

## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：SysInformerSpiImpl
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 1 个内部模块
- 易踩坑：待人工补充：本次为 2026-12-14 自动源码扫描填充（索引/@Spi/端点/依赖/入口），边界判断与坑位需模块 owner 复核
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
