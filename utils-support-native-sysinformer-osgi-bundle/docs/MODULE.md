模块：utils-support-native-sysinformer-osgi-bundle｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-sysinformer-osgi-bundle｜构建：pom.xml｜最后更新：2026-12-14

## 1. 模块说明

- 一句话定位：System Informer 采集能力的 OSGi bundle 形态：把 utils-support-native-sysinformer
        的 Java 绑定、四平台动态库与 SPI 索引打进一个 bundle，供 Felix 按坐标安装 / 升级 / 卸载。
        宿主侧 spring-support-osgi-starter 的 BundleSpiAutoPublisher 在 bundle 进入 ACTIVE
        后自动发布 SysInformerSpi，卸载时摘除。

        只做「打包 + manifest」：Java 代码与动态库都来自 utils-support-native-sysinformer，
        本模块不复写任何实现（避免同一能力两份实现）。（utils-support-native-sysinformer-osgi-bundle，utils-support-native-parent/utils-support-native-sysinformer-osgi-bundle）
- 依赖方向：上游（本模块依赖）／下游（依赖本模块）
- 边界：归属本模块的业务／不归属（见规则.md R1/R2）
- 装配入口：无 Spring 装配入口（纯库；依据：无 AutoConfiguration.imports、无 @SpringBootApplication）
- 协作契约：提供 SPI：无；消费 SPI：无（ServiceProvider.of 命中 0 处）
- 协作契约（与相邻模块）：

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| 模块功能（自动扫描未发现端点/SPI/页面入口） | 未实测 | 扫描范围：pom.xml/package.json 与 src 源码（Java 0 个文件）；需人工指认入口后回填 |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| 无 | - | - | utils-support-native-sysinformer-osgi-bundle | 不支持 | 扫描依据：META-INF/extensions 索引 0 条、@Spi 命中 0 处（无 @Spi 登记）、ServiceProvider.of 命中 0 处；本模块无 SPI 提供与消费 |

## 4. 任务：已完成

- ~~功能矩阵与 SPI 矩阵扫描填充~~（2026-12-14，证据：源码扫描 SPI 索引/@Spi/端点/依赖，汇总 temp/module-fill-report.txt；gen-module-docs -Verify）

## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 矩阵入口待人工指认（原因：自动扫描未发现端点/SPI/页面入口；前置：人工指认入口后回填 §2）

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：未识别到显式入口类（见 §2 扫描范围）
- 当前有效口径：SPI 口径：ServiceProvider + META-INF/extensions 索引 + @Spi，名称规范化大写（全局 §SPI 口径）；直接依赖 2 个内部模块
- 易踩坑：待人工补充：本次为 2026-12-14 自动源码扫描填充（索引/@Spi/端点/依赖/入口），边界判断与坑位需模块 owner 复核
- 最近一次大任务结论：2026-12-14 批量扫描填充 §1/§2/§3/§7（证据：temp/module-fill-report.txt；ops/gen-module-docs.ps1 -Verify）
