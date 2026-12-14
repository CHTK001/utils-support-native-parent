模块：utils-support-native-rdp｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-rdp｜构建：pom.xml｜最后更新：2026-12-14

## 1. 模块说明

- 一句话定位：RDP 远控原生库封装。核心流程：Java 侧通过 JNA 调用 FreeRDP 3.x 的 C 扩展 librdpj，对外暴露创建/销毁、连接/关闭、帧轮询（32 字节帧头 + BGRA 像素）、鼠标/键盘事件、状态/错误查询；配合 WebSocket 驱动浏览器 Canvas 帧。
        注意：librdpj 不随 Maven 构建，由 build.sh/build.bat 在 Linux/macOS/Windows 上编译为 native/<os>-<arch>/librdpj.so / rdpj.dll / librdpj.dylib，托管到 /native/ 即可使用。实际 RDP 连接仅连通目标主机上的 RDP 服务器。（utils-support-native-rdp，utils-support-native-parent/utils-support-native-rdp）
- 依赖方向：上游（本模块依赖）／下游（依赖本模块）
- 边界：归属本模块的业务／不归属（见规则.md R1/R2）
- 装配入口：SPI 索引 META-INF/extensions 提供 1 个接口、1 条实现登记
- 协作契约：提供 SPI：com.chua.common.support.nativeapi.RdpNativeSpi；消费 SPI：无（ServiceProvider.of 命中 0 处）
- 协作契约（与相邻模块）：

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| SPI 实现组 com.chua.common.support.nativeapi.RdpNativeSpi（1 个实现） | 支持 | META-INF/extensions/com.chua.common.support.nativeapi.RdpNativeSpi 索引（实现明细见 §3） |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| com.chua.common.support.nativeapi.RdpNativeSpi | native | com.chua.nativerdp.support.NativeRdpSpi | utils-support-native-rdp | 支持 | META-INF/extensions/com.chua.common.support.nativeapi.RdpNativeSpi 索引登记；本模块源码含实现类 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）

## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：NativeRdpSpi
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 1 个内部模块
- 易踩坑：待人工补充：本次为 2026-12-14 自动源码扫描填充（索引/@Spi/端点/依赖/入口），边界判断与坑位需模块 owner 复核
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
