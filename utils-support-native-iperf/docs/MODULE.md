模块：utils-support-native-iperf｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-iperf｜构建：pom.xml｜最后更新：2026-12-14

## 1. 模块说明

- 一句话定位：网络测速原生封装（libiperf 3.x）。Java 侧通过 JNA 调用 C 桥 chuaiperf，
        桥内部以 iperf_api.h 的程序化接口（iperf_new_test / iperf_run_client）发起一次
        客户端测速并回传统计量。chuaiperf 随本模块 jar 分发，
        由 build.sh / build.bat 编译到 native/<os>-<arch>/，未构建时能力按缺失降级。（utils-support-native-iperf，utils-support-native-parent/utils-support-native-iperf）
- 依赖方向：上游（本模块依赖）／下游（依赖本模块）
- 边界：归属本模块的业务／不归属（见规则.md R1/R2）
- 装配入口：SPI 索引 META-INF/extensions 提供 1 个接口、1 条实现登记
- 协作契约：提供 SPI：com.chua.common.support.nativeapi.SpeedTestProvider；消费 SPI：无（ServiceProvider.of 命中 0 处）
- 协作契约（与相邻模块）：

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| SPI 实现组 com.chua.common.support.nativeapi.SpeedTestProvider（1 个实现） | 支持 | META-INF/extensions/com.chua.common.support.nativeapi.SpeedTestProvider 索引（实现明细见 §3） |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| com.chua.common.support.nativeapi.SpeedTestProvider | native | com.chua.nativeiperf.support.NativeIperfSpi | utils-support-native-iperf | 支持 | META-INF/extensions/com.chua.common.support.nativeapi.SpeedTestProvider 索引登记；本模块源码含实现类 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）
- ~~iperf 门户测试真正执行 + 客户端失败语义真实验收~~（2026-12-16，证据：**先修 POM**——本模块有 4 个 `@Test` 却从未执行（父 POM `maven.test.skip/skipTests=true` 未覆盖），补 `maven.test.skip=false`/`skipTests=false` 后 `mvn -o -f utils-support-native-iperf/pom.xml test` → 4 run / 0 fail / 0 error / 0 skipped；真实调用探针 `temp/iperf-accept/IperfAcceptProbe.java` **13/13 PASS**：`available=true ver=chuaiperf 1.1.0 (iperf-api)`、端口无服务 2.5s 返回 FAILED + 可读原因 + 吞吐 0、不可达地址 21s 超时收敛（预算内）、TOTAL 模式只回汇总（total=1/success=0 不虚报）、两目标并发均返回且不互锁；**真实吞吐未测**：本机与 194 均无 iperf3 服务端，需用户提供可达端或授权临时起 loopback server）

## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：NativeIperfSpi
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 1 个内部模块
- 易踩坑：待人工补充：本次为 2026-12-14 自动源码扫描填充（索引/@Spi/端点/依赖/入口），边界判断与坑位需模块 owner 复核
- 2026-12-16 补（iperf）：① **`mvn test` 显示 BUILD SUCCESS 不代表测试跑了**——本仓库父 POM 默认 `maven.test.skip/skipTests=true`，模块不覆盖就静默跳过；必须先看 surefire 的 `Tests run` 行；② 实测失败语义：端口无服务 2.5s 内 FAILED 且原因可读（`unable to connect to server …`），不可达地址按 21s 预算超时收敛，`TOTAL` 模式只回汇总且 `success=0`，两目标并发不互锁；③ 真实吞吐必须要有 **iperf3 服务端**（本模块是纯客户端），本机与 194 都没有 iperf3，无对端时不得把失败写成「0 bps 成功」；④ Windows 平台库在 `native/iperf/win32-x86_64/chuaiperf.dll`，版本 `chuaiperf 1.1.0 (iperf-api)`。
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
