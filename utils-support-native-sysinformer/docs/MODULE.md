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
- ~~新增 `perf.snapshot` op（主机性能扩展快照，三平台：Windows/Linux/macOS，2026-12-21）~~：`lib.rs` 注册 `perf.snapshot` 分发到 `perf_platform::collect()`（`perf_windows.rs` / `perf_linux.rs` / `perf_macos.rs` 按目标平台单文件编译）；公共模型与 `smartctl -j` 合并、网卡吞吐工具在 `perf.rs`（字段与 `PerfSnapshotVO` 同名 camelCase）；`Cargo.toml` 新增 `[target.'cfg(target_os = "macos")'.dependencies] plist = "1.10"`（解析 `diskutil` / `ioreg` plist）；顺带补齐 `platform_macos.rs` 的 `ActionKind::EmptyWorkingSet / EmptySystemWorkingSets` 分支（原 macOS 目标编译失败的非穷尽 match）。验证：`cargo check --target x86_64-pc-windows-gnu / x86_64-unknown-linux-gnu / x86_64-apple-darwin / aarch64-apple-darwin` 全部 EXIT=0；Windows 本机 `cargo build --release --target x86_64-pc-windows-gnu` 出 DLL 后用 Java FFM 实测（`temp/perf-linux-200`、`temp/perf-java-probe`）：CPU 微码 0xEA / 温度 27.9°C / 上限 105.1°C / 电压 0.8V / 指令集 50 项、内存已压缩/硬件保留、磁盘 `PhysicalDrive0` GPT + `[C:, D:, E:]` + 吞吐、GPU NVIDIA 占用/温度/风扇/11 引擎（`powerW` 为该卡 `[N/A]`）；macOS 仅静态 `cargo check` + CI 构建/冒烟（未真机运行 `perf_macos.rs`）。产物已由 CI（`native-sysinformer` run 50717477242，四平台全绿）回填 `main`（提交 46f4331）；Linux `.so` 另在 200.200 宿主机用 python3 ctypes 实跑 `perf.snapshot`（ok=true 489ms：CPU/内存/vda GPT 卷与吞吐/网卡，VM 无 GPU/电池/温度源时为 null）。
- ~~`perf.snapshot` 字段覆盖审计与补全（2026-12-21 第二轮）~~：132 个叶子字段逐项核对三平台实现；补 Windows `cpu.l1Kb/l2Kb/l3Kb`（CPUID 确定性缓存参数）+ 磁盘 `logicalSectorBytes/physicalSectorBytes`（`MSFT_PhysicalDisk`）+ `temperatureC/temperatureMaxC/wearPercent/powerOnHours/powerCycles/readErrorsUncorrected/writeErrorsUncorrected`（经关联类 `MSFT_PhysicalDiskToStorageReliabilityCounter` 取 `MSFT_StorageReliabilityCounter`）；补 Linux `memory.hardwareReservedBytes`（`/proc/iomem` System RAM − `MemTotal`）+ AMD 核显 `gpu.sharedUsed`（`mem_info_gtt_used`）；补 macOS `cpu.microcode`（尝试 `machdep.cpu.microcode_version`）+ 磁盘 `logicalSectorBytes/physicalSectorBytes`（`diskutil info -plist`）。各平台无数据源恒为 `null` 的字段清单见 README `perf.snapshot` 小节。验证：四目标 `cargo check` EXIT=0；Windows 新 DLL ctypes 实测 l1=64KB/扇区 512·4096/温度 34.0℃·上限 82.0℃·磨损 0%；Linux 新 `.so` 在 200.200 宿主机实测 `hardwareReservedBytes=755551232`（/proc/iomem 4,294,413,312 − MemTotal 3,538,862,080）。
- ~~`perf.snapshot` 去命令行化（直调 C API）+ GitHub 四平台冒烟（2026-12-21 第三轮）~~：`perf_macos.rs` 的 CPU/内存改用 `libc::sysctlbyname` + Mach `host_processor_info`（两次 tick 采样出 `coreUsage`/`coreKernel`/`kernelPercent`）+ `host_statistics64(HOST_VM_INFO64)`，不再 fork `sysctl`/`top`/`vm_stat`；磁盘/GPU/电池/网卡六个分区 `std::thread::scope` 并发。`perf_linux.rs` 去掉 `lsblk` 调用（分区表类型直接读 `/dev/<dev>` 首扇区 GPT `EFI PART`/MBR `0x55AA`，序列号补 `/sys/block/<dev>/serial`、`wwid` 路径），仅保留可选 `smartctl`/`nvidia-smi`。新增 `perf-snapshot.yml`（四类 runner 构建 + `tools/sysinformer-accept/perf_snapshot_smoke.py` 字段/耗时断言）并在 `native-sysinformer.yml` 冒烟内嵌 `perf.snapshot` 断言与读数打印。
- ~~`perf.snapshot` 真机 runner 缺口收尾（2026-12-21 第四轮）~~：CI 实测抓出并修复——macOS 整型 sysctl（`machdep.cpu.family/model/stepping/microcode_version`、`kern.hv_support`）被按字符串读成乱码 → 改 `sysctl_u64` 数值解析；Apple Silicon 无 `machdep.cpu.features` → `hw.optional.*` 补齐指令集（28 项）；`diskutil list -plist` 的卷在 `APFSVolumes`（根卷挂载点在其 `MountedSnapshots[].SnapshotMountPoint`）、物理存储映射键为 `DeviceIdentifier` → 解析后 macOS 两 runner 首盘 `volumes=['/']`、合成盘 `AppleAPFSMedia`/`Disk Image` 不再计入（darwin-aarch64 5 盘→1 盘，darwin-x86_64 2 盘→1 盘）；Windows 虚拟盘可靠性计数器回报 0℃ 过滤为 `null`；Linux 非 root 分区表类型读 udev 数据库（ubuntu runner 实测 GPT）。`perf_snapshot_smoke.py` 增加首盘 `volumes` 非空断言。实测耗时：linux 454ms、darwin-aarch64 961ms、darwin-x86_64 1241ms、windows 4441ms。已知边界：macOS 仍使用并发的 `diskutil`/`ioreg`/`system_profiler`（未接 IOKit/DA FFI）、远程主机仍走精简 POSIX 探针。
- ~~`perf.snapshot` macOS 零命令行化（2026-12-22 第五轮）~~：新增 `perf_macos_iokit.rs`（CoreFoundation / IOKit / DiskArbitration FFI 直调 + POSIX `getfsstat`，对象 Drop 时 `CFRelease`/`IOObjectRelease`），`perf_macos.rs` 的磁盘 / GPU / 电池不再 fork `diskutil` / `ioreg` / `system_profiler` / `pmset`，`Cargo.toml` 去掉 `plist` 依赖。磁盘整盘来自 `IOBlockStorageDriver` 的整盘 `IOMedia`（跳过 `AppleAPFSMedia` 合成盘与 `IOHDIX`/`KDI` 磁盘映像），`Statistics` 两次采样（450ms）产出吞吐 + `activePercent` + `avgResponseMs`，`Device Characteristics.Medium Type` 产出 SSD/HDD，`Product Name`/`Revision`/`Serial Number` 补型号/固件/序列号，`Content` 产出 GPT/MBR/APM；卷由 `getfsstat` 的已挂载设备沿 `IOService` 父链归并到物理整盘；GPU 枚举 `IOAccelerator`（`PerformanceStatistics` + provider `model`，虚拟化 GPU / Apple Silicon SoC 名兜底），电池枚举 `AppleSmartBattery`。`perf-snapshot` 四平台实测（run 50934905788）：linux 452ms、darwin-aarch64 483ms、darwin-x86_64 520ms、windows 4695ms（macOS 由 ~1.1s 降到 ~0.5s，等于 450ms 采样窗口 + 并发调度）；两 macOS runner 首盘 `volumes=['/']`、`disks n=1`，ARM VirtIO→SSD/GPT/512B，Intel VEERTU→SATA/HDD/GPT/固件 209。已知边界：macOS `physicalSectorBytes`、`health`（原生）不提供，SMART 细分依赖可选 `smartctl`；GPU `usagePercent`/`memoryTotal` 仅真机加速器提供（虚拟化 GPU 只填 `In use system memory` 与名称）；远程主机仍走精简 POSIX 探针。
- ~~`perf.snapshot` Windows NVMe SMART/Health 直读（2026-12-22 第六轮）~~：`perf_windows.rs` 新增 `nvme_protocol_query`/`apply_nvme_smart`，对 NVMe 盘用 `IOCTL_STORAGE_QUERY_PROPERTY`（`StorageAdapterProtocolSpecificProperty` + `ProtocolTypeNvme`）直读 SMART/Health 日志页（0x02，512B）与 Identify Controller（CNS 0x01，4KB），补齐 `MSFT_StorageReliabilityCounter` 不暴露的 `criticalTemperatureC`（CCTEMP）与 20 项 NVMe 日志字段，`Critical Warning≠0` 时 `health=Warning`。输入缓冲区布局经实机验证：协议数据紧跟 `QueryType`（偏移 8），按 `sizeof(STORAGE_PROPERTY_QUERY)`=12 对齐会返回 `ERROR_INVALID_PARAMETER(87)`；`CreateFileW` 先以 0 权限打开、失败再退回 `GENERIC_READ|GENERIC_WRITE`；非 NVMe 盘 / 无权限静默跳过（保持 WMI 口径，虚拟盘温度 0 仍过滤）。验证：本机 `cargo build --release`（x86_64-pc-windows-gnu）出 3,471,906B DLL，ctypes 加载 Samsung SSD 980 实测 `perf.snapshot` 全绿——temp 39℃/max 82℃/crit 85℃/wear 31%/spare 100·10%/POH 6352/cycles 25033/unsafe 324/mediaErr 0/errLog 0/dataUnits 1.78e8·2.39e8/hostCmds 3.56e9·3.06e9/busy 16892min/sensor 39·68℃/thermalT2 199 次 31min；`perf_snapshot_smoke.py --platform windows` 断言全过。CI（run 50948209647）四平台全绿并回填 `build/sysinformer-native-artifacts`（`23ba01e`）→ main（`9c5869f`，仅 windows-x86_64 sysinformer.dll 变更 1,193,472→1,199,616B，linux/darwin 字节一致），重建本地 jar（2,252,144 / 2,250,052B，jar 内 dll 与 main 一致），并用 CI 构建的 MSVC dll ctypes 实测 Samsung SSD 980：temp 37℃/max 82℃/crit 85℃/wear 31%/spare 100·10%/POH 6353/cycles 25033/unsafe 324/mediaErr 0/errLog 0/sensor 37·64℃/thermalT2 199 次 31min 全部有值。


## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：SysInformerSpiImpl
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 1 个内部模块
- 易踩坑：待人工补充：本次为 2026-12-14 自动源码扫描填充（索引/@Spi/端点/依赖/入口），边界判断与坑位需模块 owner 复核
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
