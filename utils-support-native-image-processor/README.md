# utils-support-native-image-processor

图像处理 Rust 原生库绑定：`resize` / `erode` / `dilate` / `binarize` / `rotate`。
通过 JDK FFM（`java.lang.foreign`）调用扁平 C ABI，带**共享内存零拷贝协议**。

> 2026-12-21 由 `utils-support-common-starter` 的
> `com.chua.common.support.image.processor.RustImageProcessor` 迁入。
> 迁入原因：该类持有 FFM `Linker`/`SymbolLookup`、自己加载并绑定原生符号，属「原生实现」；
> 按仓库分层，原生加载与绑定只在 native 仓，common 只保留 `ImageProcessor` 契约与门户。

## 用法

调用方**不需要直接 new 本类**，走 common 的门户即可：

```java
import com.chua.common.support.image.ImageProcessors;
import com.chua.common.support.image.ImageProcessor;

ImageProcessor processor = ImageProcessors.getProcessor();   // 按 @SpiOrder 自动选实现
if (processor.available()) {
    byte[] out = processor.process(pngBytes, "resize", Map.of("width", 800, "height", 600));
}
```

也可以 `ImageProcessors.from(bytes).resize(800, 600).toBytes()` 这类流畅 API，
底层同样按 `@SpiOrder` 选择实现，本模块的处理器 order = 100（原生优先）。

## SPI

| 项 | 值 |
| --- | --- |
| 契约 | `com.chua.common.support.image.ImageProcessor` |
| 别名 | `image-processor`（`@Spi("image-processor")`） |
| 顺序 | `@SpiOrder(100)`（原生优先于纯 Java 实现） |
| 实现 | `com.chua.nativeimageprocessor.support.NativeImageProcessor` |
| 索引 | `src/main/resources/META-INF/extensions/com.chua.common.support.image.ImageProcessor` |

## 原生库从哪来

本模块**自带**四平台产物：`src/main/resources/native/{windows-x86_64,linux-x86_64,darwin-x86_64,darwin-aarch64}/`，
由 `.github/workflows/native-image-processor.yml` 在各自 runner 上构建并校验（导出符号 + 架构 + 真调用 resize）。

Rust 源在 `src/main/rust/`（`process_image` / `process_image_shared` / `free_result` / `image_processor_abi_version`）。
产物回填到分支 `build/image-processor-native-artifacts`，由维护者合并回 main。

产物缺失或平台不匹配时：

- `NativeImageProcessor.available()` 返回 `false`
- 门户自动降级到其它 `ImageProcessor` 实现（JDK/AWT）
- **不会让宿主启动失败**（`static` 块里 catch 全部 Throwable，只 WARN）

## 原生协议

| 符号 | 签名 | 说明 |
| --- | --- | --- |
| `process_image` | `ptr(input, len, json) -> ptr` | malloc 版：返回「前 4 字节小端长度 + 图像数据」，用完调 `free_result` |
| `process_image_shared` | `long(input, len, json, out, capacity)` | 共享内存版：>0 写入字节数；<0 容量不足（绝对值是所需字节数），扩容后重试一次；=0 失败 |
| `free_result` | `void(ptr)` | 释放 `process_image` 返回的内存 |

有 `process_image_shared` 时优先走它（零 malloc/free）；v0.1 库没有该符号，自动回退 malloc 版。

## 构建

```bash
mvn -o -q -f utils-support-native-image-processor compile -DskipTests
```

本模块 `release 25` 且启用 `--enable-preview`（FFM API 需要）。

## 被谁使用

`ImageUtils`（deeplearning-starter）等经 `ImageProcessors.getProcessor()` 取用，
不直接依赖本模块的类。**引入本模块即获得原生加速；不引入则门户自然回退到纯 Java 实现。**
