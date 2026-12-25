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
- ~~`perf.snapshot` macOS 零命令行化（2026-12-22 第五轮，已取代第四轮「未接 IOKit/DA」边界）~~：新增 `perf_macos_iokit.rs`（CoreFoundation / IOKit / DiskArbitration FFI 直调 + POSIX `getfsstat`，对象 Drop 时 `CFRelease`/`IOObjectRelease`），`perf_macos.rs` 磁盘/GPU/电池不再 fork `diskutil`/`ioreg`/`system_profiler`/`pmset`，`Cargo.toml` 去掉 `plist`。磁盘整盘来自 `IOBlockStorageDriver` 的整盘 `IOMedia`（跳过 `AppleAPFSMedia`/`IOHDIX`/`KDI`），`Statistics` 两次采样出吞吐 + `activePercent` + `avgResponseMs`，`Device Characteristics.Medium Type`→SSD/HDD、`Content`→GPT/MBR/APM；卷由 `getfsstat` 挂载设备沿 `IOService` 父链归并到物理整盘；GPU 枚举 `IOAccelerator`、电池 `AppleSmartBattery`。CI run 50934905788 四平台全绿：linux 452 / macOS ARM 483 / macOS Intel 520 / windows 4695ms（macOS 由 ~1.1s 降到 ~0.5s）。回填 main `54b3914`，jar 重建 + `PerfPackagedProbe` 验证。
- ~~`perf.snapshot` NVMe SMART/Identify 原生直读：Windows（2026-12-22 第六轮）+ Linux（第七轮）~~：把 NVMe SMART/Health 日志页（0x02，512B）与 Identify Controller（CNS 0x01，4KB）解析提取为跨平台共享函数 `perf.rs::apply_nvme_health_log` / `apply_nvme_identify_cctemp`（已在真实 Samsung SSD 980 上验证字节布局）。Windows 用 `IOCTL_STORAGE_QUERY_PROPERTY`（`StorageAdapterProtocolSpecificProperty`+`ProtocolTypeNvme`，输入协议数据须紧跟 `QueryType` 偏移 8，按 `sizeof(STORAGE_PROPERTY_QUERY)`=12 对齐会返回 `ERROR_INVALID_PARAMETER(87)`）；Linux 用 `NVME_IOCTL_ADMIN_CMD`（`/dev/nvmeX`，Get Log Page cdw10=(127<<16)|0x02，nsid=0xFFFFFFFF；Identify opcode 0x06 CNS 0x01）。补齐 `criticalTemperatureC`(CCTEMP) 与 `unsafeShutdowns/sparePercent/spareThresholdPercent/mediaErrors/errorLogEntries/controllerBusyMinutes/hostRead|WriteCommands/dataUnitsRead|Written/sensor1C·2C/warning|criticalTempTimeMin/thermalMgmtT1|T2`，`Critical Warning≠0`→`health=Warning`；非目标盘型/无权限静默跳过（保持 WMI 或 null 口径）。验证：Windows CI run 50948209647 + 本机真实 980（temp 37/crit 85/wear 31/spare 100·10/POH 6353/cycles 25033/unsafe 324/各计数全有值）；Linux CI run 50966024317 全绿，非 root runner 优雅返回 null（451ms 无回归），真实 root Linux 复用同一已验证解析填充。回填 main：Windows `9c5869f`、Linux `913b2a5`；jar 重建 2,251,101/2,249,009B，四个内嵌二进制均 MATCH CI main。
- 本轮并行风险处理：`origin/main` 期间被其它会话 `chore(sync)` 覆盖——`perf_macos.rs` 一度被回退成旧 `plist` 版而 `Cargo.toml` 已无 `plist` 依赖，致 CI darwin `cannot find crate plist`（run 50963030654 darwin 失败）。已从 `affe79b` 还原零命令行版并推 `1440a7f`，perf-snapshot 四平台复绿；另一次 `paths`+`paths-ignore` 并存的 workflow 触发收窄改动被 GitHub 判为非法配置（已回退 `8a7d229`，GitHub Actions 不允许同一触发里两者并存）。本工作树每次推送前均 `git fetch`+`rebase origin/main` 并复查 `perf_macos.rs` plist 计数与 `apply_nvme_smart_linux` 存在性。
- ~~`perf.snapshot` 按「每字段须有真实代码路径」审计补空壳（2026-12-22 第八轮）~~：对三平台逐字段做 token 级审计，区分「无代码路径」与「OS 无公开 API（ring/tdp/MSR 类返回 null 属诚实而非空壳）」。补的有源字段：Windows `gpu.directXVersion`（读注册表 `HKLM\SOFTWARE\Microsoft\DirectX\MaxFeatureLevel` → `d3d_feature_level` 映射成 `DirectX 12.1`，回落 `Version`；本机 GTX 1650 实测 `DirectX 12.1`）；macOS `battery.chemistry`（`AppleSmartBattery.Chemistry` 或嵌套 `BatteryData.chemistry`）与 `battery.manufacture_date`（`ManufactureDate` 打包解年月日，越界即 null 不猜）。补 `perf_snapshot_smoke.py` 的 NVMe SMART 合理性断言（仅对 busType=NVMe 且字段非 null 校验温度/磨损/备用/计数范围，VM/非 root 自动跳过不误报）。验证：四目标 cargo check EXIT=0；本机 Windows 真实 GPU/NVMe 通过；CI run 50994272478 四平台全绿 + 产物回填。提交：`0e5c3e4`（代码）、`43ae409`（回填 windows+darwin 产物，linux .so 不变），jar 重建 2,252,843/2,250,751B，四个内嵌二进制均 MATCH CI main。仍未实现且无公开源的字段（各平台 `cpu.ringFreqMhz/ringMaxFreqMhz/ringMinFreqMhz/ringRatio/avgEffectiveFreqMhz/tdpW`、Windows `cpu.pl1W/pl2W/pl*TimeWindowMs`、macOS CPU 温度/电压/上限与 GPU 频率/风扇/功耗上限等，均需 MSR/SMC 私有接口，仅 root powermetrics 部分可得）保持 null 并在 README 标注为平台限制。
- ~~`perf.snapshot` 哨兵值不当真实数据（2026-12-22 第九轮）~~：`cpu.microcode` 此前把「无微码/未知」哨兵当真实版本号输出——Linux 读到 `/proc/cpuinfo` 的 `0xffffffff`、macOS 读到 `machdep.cpu.microcode_version=0`（云上/ARM/VM 常见，CI 实测复现）。修复：两端将 0 与 0xFFFF_FFFF(_FFFF_FFFF) 归 null，真实值（如 0xEA）照旧；Windows `cpu_microcode` 本已 guard 0/MAX。验证：perf-snapshot run 51002918520 四平台全绿，linux runner `microcode=None`（原 0xffffffff）、macOS 两 runner `microcode=None`（原 0x0）；native-sysinformer run 51002918470 全绿 + 产物回填 `80af29a`→main `bc724fd`（linux .so 与 darwin 两 .dylib 更新，windows .dll 源未变），jar 重建 2,253,018/2,250,926B，四个内嵌二进制均 MATCH CI main。
- ~~`perf.snapshot` native 契约补齐 collectedAt 时间戳（2026-12-22 第十轮）~~：真机（192.168.200.200 host ns，用已入库 CI 产物 ctypes 跑）审计发现 native JSON `collectedAt` 恒 null（模型声明但三平台 collect() 从未赋值，属"无代码路径"）。注：spring-support `NativePerfCollector` 会在 Java 层按本机时区覆盖，门户显示不受影响；但 native `.so` 是独立契约，直接 ctypes 调用者拿到 null 不自洽。修复：`perf.rs` 新增 `now_utc_text()`（`UNIX_EPOCH` + 纯整数 `civil_from_days` 历法换算，不引 chrono）输出 `YYYY-MM-DDTHH:MM:SSZ`，三平台 collect() 各设 `snap.collected_at`；`perf_snapshot_smoke.py` 增加 collectedAt ISO 正则断言。验证：四目标 cargo check EXIT=0；本机 Windows 真实 DLL ctypes `collectedAt=2026-12-22T11:49:23Z`（对得上当前 UTC）、smoke `--platform windows` 全绿（含 `ASSERT ok collectedAt`）。待 CI 四平台全绿后按 LVM 产物一并回填。
- ~~`perf.snapshot` 补齐 CPU 有效频率/TDP，删除无用户态来源的 ring 字段（2026-12-23 第十二轮）~~：逐字段全 crate 代码审计（含 `.push` 式写入，纠正早先单文件正则假阴性）发现 6 个 CPU 字段全 crate 从未赋值=真·空壳。分类处理：A) `avg_effective_freq_mhz` 有真实来源→实现（Linux `cpufreq/stats/time_in_state` 各档频率×驻留时间加权，无则回落 scaling_cur 均值）；B) `tdp_w` 有真实来源→实现（Linux SMBIOS Type 4 offset 17 Max Power Performance，0x00/0xFE/0xFF 视为未提供，需 root）；C) `ring_freq_mhz/ring_max/ring_min/ratio` 仅 ring0/MSR、用户态任何平台无公共 API→从 native 契约删除，杜绝空壳且不造假。验证：四目标 cargo check EXIT=0；Linux 容器原生 `cargo test --lib` 6 passed（`time_in_state_weighted` 加权数学 + 多状态列 + 空/垃圾输入 + `tdp_from_type4` offset/哨兵/短结构 全对账）；200.200 真机（KVM，无 cpufreq/DMI）实测 ring 键已消失、新键 null（正确优雅降级）、core_usage/collectedAt 无回归。需同步发布 utils-support-native-sysinformer、utils-support-native-sysinformer-java8 与上层 spring-api-support-common-server-starter。



## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- `native-java-compile` 夹具链：本模块 `src/ci-fixture/` 提供 `native-parent` 全反应堆编译所需的 `com.chua` 契约夹具（`utils-support-common-starter` + `osgi-bundle` + `crawler` + 父链 pom），版本跟随根 pom 的 `<utils.version>`。**升级 utils.version 或 common-starter 增删契约类时必须同步刷新夹具**，否则 CI 会以「找不到符号」形式失败且 GitHub 日志下载受权限限制、难以定位（2026-12-25 实测：夹具 jar 停在 12-01 旧构建 6,239,045B / 3397 条目、缺 `com/chua/common/support/network/client/Client.class`，导致 `native-smb` 编译失败；换成与本机 Maven 仓逐字节一致的 7,585,824B / 4073 条目后 Actions run `51738478904` 全绿）。诊断手段：`native-java-compile.yml` 已改为把 `/tmp/err-real.txt` 的实质错误行写进 Step Summary 与逐行 error annotation，无需 job log 下载权限即可读。

- 关键类/入口：SysInformerSpiImpl
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 1 个内部模块
- 易踩坑：待人工补充：本次为 2026-12-14 自动源码扫描填充（索引/@Spi/端点/依赖/入口），边界判断与坑位需模块 owner 复核
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
