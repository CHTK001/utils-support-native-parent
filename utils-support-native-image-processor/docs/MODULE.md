模块：utils-support-native-image-processor｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-image-processor｜构建：pom.xml｜最后更新：2026-12-24

## 1. 模块说明

- 一句话定位：图像处理 Rust 原生库的 FFM 绑定与 `ImageProcessor` SPI 实现（resize/erode/dilate/binarize/rotate，含共享内存零拷贝协议）（utils-support-native-image-processor，utils-support-native-parent/utils-support-native-image-processor）
- 依赖方向：上游 `utils-support-common-starter`（`ImageProcessor` 契约、`NativeLoader`/`NativeUtils` 受控加载器）、lombok（provided）／下游：宿主经 common 的 `ImageProcessors` 门户取用，不直接依赖本模块类
- 边界：归属本模块的是**原生加载与 FFM 绑定**（`Linker` / `SymbolLookup` / 符号解析 / malloc 与共享内存两种协议）。不归属：`ImageProcessor` 契约、`ImageProcessors` 门户、`ImagePipeline` 编排均留在 common；纯 Java 的 JDK/AWT 实现也在 common。**本模块自带四平台 `image_processor` 产物**（`src/main/resources/native/<平台>/`，由 CI 构建并校验）
- 装配入口：SPI 索引 `META-INF/extensions/com.chua.common.support.image.ImageProcessor` → `com.chua.nativeimageprocessor.support.NativeImageProcessor`；无 Spring 装配入口（纯库）
- 协作契约：提供 SPI：`ImageProcessor`（别名 `image-processor`，order 100）；消费 SPI：无
- 协作契约（与相邻模块）：调用方用 `ImageProcessors.getProcessor()` 或 `ImageProcessors.from(bytes)` 取用，**不要直接 new `NativeImageProcessor`**；原生库缺失时 `available()=false`，门户自动降级到 JDK/AWT 实现，不让宿主启动失败

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| 图像处理（resize / erode / dilate / binarize / rotate） | 支持 | `NativeImageProcessor#process(byte[], String, Map)`；原生库存在并成功加载时可用 |
| 共享内存零拷贝协议 | 支持（有则用） | `process_image_shared` 符号存在时首选；返回值 &gt;0 写入字节数、&lt;0 容量不足（绝对值所需字节数）扩容重试一次、=0 失败 |
| malloc 协议（v0.1 兼容） | 支持 | `process_image` 返回「前 4 字节小端长度 + 数据」，读完调 `free_result` 释放 |
| 原生库缺失时降级 | 支持 | `static` 块 catch 全部 Throwable，仅 WARN；`available()` 返回 false，门户按 `@SpiOrder` 回退到纯 Java 实现 |
| 内置原生二进制 | 支持（四平台齐全） | 四平台产物已入库 `src/main/resources/native/{windows-x86_64,linux-x86_64,darwin-x86_64,darwin-aarch64}/`，来自 CI `native-image-processor` run `51203871528`（四腿全 success + collect 回填 `build/image-processor-native-artifacts`）；Rust 源在 `src/main/rust/`，`.github/workflows/native-image-processor.yml` 构建并做导出符号整 token 断言 + 架构断言 + 真调用冒烟 |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| `com.chua.common.support.image.ImageProcessor` | image-processor | `com.chua.nativeimageprocessor.support.NativeImageProcessor` | utils-support-native-image-processor | 支持 | `@Spi("image-processor")` + `@SpiOrder(100)` + 索引 `META-INF/extensions/com.chua.common.support.image.ImageProcessor` |

## 4. 任务：已完成

- ~~从 common 迁入 Rust 图像处理器：`common/support/image/processor/RustImageProcessor` → 本模块 `NativeImageProcessor`，包名 `com.chua.nativeimageprocessor.support`，SPI 别名与 order 不变~~（2026-12-21，证据：`mvn -o -q compile -DskipTests` EXIT=0；产物 `NativeImageProcessor.class`；SPI 索引内容正确；编码 BOM=0 / NOT_UTF8=0 / U+FFFD=0；common-starter 移除后同样编译 EXIT=0）

- ~~补四平台产物 CI 腿：`.github/workflows/native-image-processor.yml`（四平台构建 + 导出符号 + 架构 + 真调用冒烟），冒烟脚本 `tools/image-processor-accept/smoke.py`~~（2026-12-23，证据：工作流照 `native-sysinformer.yml` 形态，matrix 四腿 `windows-2022` / `ubuntu-22.04` / `macos-15-intel`（原生 x86_64 才能 dlopen）/ `macos-15`；导出断言 `process_image` / `process_image_shared` / `free_result` / `image_processor_abi_version` 四个整 token + 负例对照；架构断言按平台 `file` 匹配；冒烟真调用 resize 64×64→32×32、共享协议「容量不足→扩容」契约、未知 op 必须拒绝；产物回填 `build/image-processor-native-artifacts` 且不把 workflow 文件带进产物分支。**本机 Windows 实跑**：cargo `release` 退出码 0 产出 `image_processor.dll` 1003520B，`smoke.py` 7/7 PASS（`abi_version=2`、resize 输出 221B 的真 PNG 32×32、`free_result` 释放、`process_image_shared` 容量不足返回 -221、扩容后成功、未知 op 返回空指针）；YAML 经 PyYAML 解析通过、4 腿矩阵与 8 个 build 步骤齐全。**未做**：Linux/macOS 三腿只能等 CI 首跑（本机无 osxcross/跨平台 dlopen），产物回填后 `available()` 才在非 Windows 主机变为 true）

- ~~补四平台产物并入库：经 CI `native-image-processor` run `51203871528`（push `d8dc385` 触发）四腿构建 + 冒烟，回填产物入库 `src/main/resources/native/`~~（2026-12-23/24，证据：CI run `51203871528` 五 job 全 success（`windows-x86_64` / `linux-x86_64` / `darwin-x86_64` / `darwin-aarch64` / `commit artifacts back`，耗时 00:02:34–00:07:23）；回填分支 `origin/build/image-processor-native-artifacts` 含四平台产物 `darwin-aarch64/libimage_processor.dylib` 998192B（Mach-O arm64）/ `darwin-x86_64/libimage_processor.dylib` 1072392B（Mach-O x86_64）/ `linux-x86_64/libimage_processor.so` 1166128B（ELF x86-64）/ `windows-x86_64/image_processor.dll` 1012736B（PE x86-64）；magic/cputype 逐文件核验；CI 产出的 Windows dll 在本机复跑 `tools/image-processor-accept/smoke.py` 7/7 PASS；MODULE.md §2/§6 同步）

## 5. 任务：进行中

- 暂无

## 6. 任务：未完成

- 暂无（四平台产物已入库；Linux/macOS 运行时真调用由 CI 的 `Runtime smoke` 步骤在同一 run 内验证，见 §4）

## 7. 上下文说明（大任务后必更新）

- **为什么独立成模块**：`NativeImageProcessor` 持有 FFM `Linker`/`SymbolLookup` 并自己加载绑定原生符号，属「原生实现」。按 `规则.md` 与 native 仓 AGENTS.md，原生加载与绑定只应在 native 仓；common 只留契约与门户（`ImageProcessor` / `ImageProcessors` / `ImagePipeline`）。
- **迁入时只改包名**：`com.chua.common.support.image.processor.RustImageProcessor` → `com.chua.nativeimageprocessor.support.NativeImageProcessor`，类名同步；**SPI 别名 `image-processor` 与 `@SpiOrder(100)` 保持不变**，所以经门户取用的调用方零改动（`ImageUtils` 等）。原类名 `RustImageProcessor` 已不存在于 common，不要再按旧 FQN 引用。
- **与 `utils-support-native-imageopt` 不是同一能力**：imageopt 是 `ImageOptSpi`（PNG deflate 压缩 / 调色板量化，libdeflate + libimagequant），本模块是 `ImageProcessor`（几何变换与形态学）。两者并列为不同 native 模块，不要合并。
- **原生库来源**：Rust 源在本模块 `src/main/rust/`，四平台产物由 `.github/workflows/native-image-processor.yml` 构建并回填 `src/main/resources/native/<平台>/`（此前记录「仓库内搜不到 Rust 源码」已过时）。加载时仍会回退到 `NativeLoader` 搜索路径（`java.library.path` / `~/.native/`）。
- 关键类/入口：`com.chua.nativeimageprocessor.support.NativeImageProcessor`（唯一类）
- 易踩坑：① 本模块 `release 25` 且 `--enable-preview`，运行宿主也需 `--enable-preview` 与 `--enable-native-access=ALL-UNNAMED`；② 共享内存协议的返回值语义易错——负数不是错误而是「容量不足，绝对值是所需字节数」，当错误直接抛会丢掉一次本可成功的大图处理；③ `readResult` 的 `finally` 里释放 `free_result` 异常必须吞掉，否则会用释放异常覆盖真正的处理结果/异常。
