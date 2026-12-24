# utils-support-native-parent

预编译 native 二进制库（Rust cdylib）的 Maven 聚合项目，独立于 Java 代码分发。所有 native 库通过 Rust 编写并编译为平台相关动态链接库，以 jar 形式发布到 GitHub Packages。

## 模块

| 模块 | 说明 | JDK | 被以下模块声明依赖 |
|---|---|---|---|
| `utils-support-native-anydoc` | anydoc 文档解析（doc/docx/pdf/ppt/pptx/rtf/epub/xlsx/csv 等 14 种 → Markdown，C-ABI + FFM） | **25** | 无 |
| `utils-support-native-cmd` | 命令会话 native 执行器（进程/会话/整树终止，C-ABI + FFM，SPI 名 `native`） | **25** | 无（按需直接引用） |
| `utils-support-native-cuda` | CUDA 运行时库（cudart/cublas/cudnn）环境检测与自动安装 | 1.8 | 无 |
| `utils-support-native-datarecovery` | 数据恢复 Rust native 库（JNI） | 1.8 | 无（原装配壳 `utils-support-datarecovery-starter` 已删除，宿主按坐标直接引用本模块） |
| `utils-support-native-ffmpeg` | FFmpeg RTMP native 库（JNI，`RegisterNatives`） | 1.8 | `utils-support-ffmpeg-rust-starter` |
| `utils-support-native-filesearch` | 文件搜索 Rust native 库（WizTree 能力，JNI） | **25** | `utils-support-filesearch-starter` |
| `utils-support-native-filesearch-java8` | 文件搜索 Rust native 库的 Java 8 JNA 绑定（同一组扁平 C ABI，独立于 25 档主模块） | 1.8 | 无 |
| `utils-support-native-filestorage` | 文件存储 Rust native 库（URL 参数解析 + 图片滤镜 + HEIC 预览转码） | 1.8 | 无 |
| `utils-support-native-imageopt` | 图片压缩 native 库（libdeflate deflate 内核 + libimagequant 调色板量化内核，FFM） | **25** | `utils-support-image-starter` |
| `utils-support-native-image-processor` | 图像处理 Rust native 库（resize/erode/dilate/binarize/rotate，FFM，带共享内存零拷贝协议） | **25** | 无（经 common `ImageProcessors` 门户按 SPI 取用） |
| `utils-support-native-headless` | 无头环境 native 支持 | 1.8 | 无 |
| `utils-support-native-libjpeg-turbo` | libjpeg-turbo TurboJPEG（SIMD JPEG 编解码，FFM） | **25** | `utils-support-image-starter` |
| `utils-support-native-needle` | Needle 工具调用 / 结构化抽取引擎（cactus-compute，FFM） | **25** | `utils-support-deeplearning-needle-starter` |
| `utils-support-native-nmap` | Nmap 扫描 API + native 库（JNI），`NmapScanner` / `NmapSpi` | 1.8 | `utils-support-common-starter`（契约） |
| `utils-support-native-link` | common `LinkSocket` 门户的 native 实现（Linux AF_PACKET 原始帧 Rust JNI；Windows 邻居表 ARP 预过滤）+ ARP 预过滤 | **25** | `utils-support-common-starter`（门户/契约，按需直接引用本模块取得 native 实现） |
| `utils-support-native-mail` | common `Server` 门户的邮件服务器 native 实现（SMTP / POP3 / IMAP 线协议 Rust JNI，存储经 common `Engine` 契约落库） | **25** | `utils-support-common-starter`（`Server` 门户 / `Engine`）、`utils-support-datasource-starter`（Engine SPI 内置实现）；部署侧按坐标直接引用 |
| `utils-support-native-smb` | SMB2/3 服务端 Rust native 库（smb-server crate，FFM） | **25** | `utils-support-smb-starter` |
| `utils-support-native-sqlite` | SQLite update_hook 原生动态库（环形缓冲 + JSON 事件） | 1.8 | `utils-support-sqlite-starter`、`spring-api-support-system-starter` |
| `utils-support-native-video-codec` | H.264/H.265/H.266 编解码（JNI） | 1.8 | `utils-support-example-starter` |
| `utils-support-native-video-processor` | Video HLS 转码 Rust native 库（JNI） | 1.8 | 契约 `VideoProcessorSpi`（实现与加载器同在本模块） |

「无」表示当前没有任何 pom 声明依赖它（据全仓 pom 扫描）；这些模块仍可被应用直接引用，
不代表已废弃。

## 平台产物矩阵

仓库内 `src/main/resources/native/<platform>/` 的实际情况（`✅` 已入库，`—` 未提供）：

| 模块 | windows-x86_64 | linux-x86_64 | darwin-x86_64 | darwin-aarch64 | 构建入口 |
|---|---|---|---|---|---|
| anydoc | ✅ | ✅ | ✅ | ✅ | `native-anydoc.yml` |
| cmd | ✅ | CI 回填 | CI 回填 | CI 回填 | `native-cmd.yml` |
| datarecovery | ✅ | ✅ | ✅ | ✅ | `native-datarecovery.yml` |
| ffmpeg | ✅ | ✅ | ✅ | ✅ | `native-matrix.yml` |
| filesearch | ✅ | ✅ | ✅ | ✅ | `native-filesearch.yml` |
| filestorage | ✅ | ✅ | ✅ | ✅ | `native-matrix.yml` |
| headless | ✅ | ✅ | ✅ | ✅ | `native-matrix.yml` |
| imageopt | ✅ | CI 回填 | CI 回填 | CI 回填 | `native-imageopt.yml` |
| image-processor | ✅ | ✅ | ✅ | ✅ | `native-image-processor.yml` |
| libjpeg-turbo | ✅ | ✅ | ✅ | ✅ | `native-libjpeg-turbo.yml` |
| metrics | — | ✅ | ✅ | ✅ | `native-matrix.yml`（Windows 腿已按设计移除：Win 指标由 `sysinformer` 提供，见 workflow `exclude`） |
| nmap | ✅ | ✅ | ✅ | ✅ | `native-nmap.yml` |
| smb | ✅ | ✅ | ✅ | ✅ | `native-matrix.yml` |
| link | ✅ | ✅ | ✅ | ✅ | `native-link.yml`（Windows/Linux/macOS 五平台；邻居表/ARP 预过滤全平台，原始帧 I/O 仅 Linux；macOS ARM64 邻居表实现已修正，独立 runner smoke 受 GitHub 队列限制待执行） |
| mail | ✅ | ✅ | ✅ | ✅ | `native-mail.yml`（Windows x86_64 / Linux x86_64 门户测试 5/5；darwin 双架构为容器 `cargo zigbuild` 交叉产物，仅 `file`+导出符号断言，未在 macOS dlopen 运行） |
| sqlite | ✅ | ✅ | ✅ | ✅ | `native-sqlite.yml` |
| sysinformer | ✅ | ✅ | ✅ | ✅ | `native-sysinformer.yml` |
| video-codec | ✅ | ✅ | ✅ | ✅ | `native-matrix.yml` |
| video-processor | ✅ | ✅ | ✅ | ✅ | `native-matrix.yml` |
| rdp | ✅ | — | — | — | 无 CI（Java 桥仅实现 Windows） |
| needle | — | — | — | — | 无 native 源码 |
| cuda | — | — | — | — | 仅环境检测，无动态库 |

`imageopt` 的 Linux/macOS 产物由 `native-imageopt.yml` 在四个平台分别构建，
成功后回填到分支 `build/imageopt-native-artifacts`，合并回 `main` 后才会出现在上表的
`src/main/resources/native/` 下。

`anydoc` 的四平台产物由 `native-anydoc.yml` 各自构建（导出符号断言 + 架构校验 +
ctypes 运行时冒烟），回填分支 `build/anydoc-native-artifacts` 后人工合并回 `main`。
`darwin-x86_64` 腿的冒烟按矩阵 `smoke: false` 跳过（`macos-15` 是 arm64 runner，
x86_64 dylib 无法 dlopen），属设计内。

### 未完成项说明

- **rdp**：`RdpjBridge` 硬编码 `rdpj.dll` 与 `native/rdpj/win32-x86-64/`，并在非 Windows 平台直接抛
  `IOException`。只补 `.so`/`.dylib` 无法被 Java 侧加载，需先改造桥接层的库名与资源目录解析。
- **needle**：仓库内没有 native 源码，能力来自上游 crate，不产出动态库。
- **cuda**：只做运行时环境检测，不分发动库。
- **link**：唯一 `arp` SPI 实现归 `utils-support-native-link`（原 `utils-support-native-arp` 已删除，避免双实现）。Linux `AF_PACKET` 原始帧 I/O；Linux/Windows/macOS 邻居表用于 ARP 预过滤。五平台二进制已入库；`native-link.yml` 构建/校验并回填五平台产物，Linux root 下测原始帧与 VLAN；macOS 邻居表 `NET_RT_FLAGS` 实现已修正，独立 ARM64 runner smoke 因 GitHub runner 队列三次未分配而取消，未形成 Mac 真机通过证据。调用失败按 fail-open 处理。

## 编译级别与运行时要求

父 POM 未配置 `maven.compiler.release`，默认落到 `target 1.8`。整个仓库只维护两档：

| 档位 | 适用 | 模块 |
|---|---|---|
| **1.8**（父 POM 默认） | 纯 Java / 传统 JNI（`native` 方法）/ JNA 绑定，无新语法 | cuda、datarecovery、ffmpeg、filesearch-java8、filestorage、headless、nmap、sqlite、video-codec、video-processor |
| **25**（模块内显式配置） | 使用 `java.lang.foreign`（FFM，JDK 22+）或 `record`，或需 `--enable-preview` | anydoc、filesearch、imageopt、libjpeg-turbo、metrics、needle、smb、uia、wechat |

**引用 25 档模块的应用运行时必须是 JDK 25**（CI 亦为 temurin 25）；1.8 档模块可运行于更早的 JDK。
新增 native 模块时请按此二选一，不要引入第三档。

两个细节：

- `native-filesearch` 不含 FFM，但它用到 `record`，父 POM 默认的 1.8 会报「-source 8 中不支持 记录」，故仍归 25 档。
- `native-needle` 使用 FFM 的**最低**要求是 22，这里取 25 仅为与同档模块一致、便于审计。


## 使用方式

### Maven

```xml
<repositories>
    <repository>
        <id>github</id>
        <url>https://maven.pkg.github.com/CHTK001/utils-support-native-parent</url>
    </repository>
</repositories>

<dependency>
    <groupId>com.chua</groupId>
    <artifactId>utils-support-native-xxx</artifactId>
    <version>4.0.0.41</version>
</dependency>
```

### Gradle

```kotlin
repositories {
    maven {
        url = uri("https://maven.pkg.github.com/CHTK001/utils-support-native-parent")
    }
}

dependencies {
    implementation("com.chua:utils-support-native-xxx:4.0.0.41")
}
```

## GraalVM 支持

本项目为 GraalVM Native Image 提供了开箱即用的元数据（位于各模块 `src/main/resources/META-INF/native-image/com.chua/<module>/`）：

- `resource-config.json`：将 `native/**` 平台动态库与 `META-INF/services/**` SPI 声明打入原生镜像；
- `jni-config.json`：`utils-support-native-video-codec` 的 JNI 类（`NativeVideoCodec`）及其全部 native 方法签名；
- `reachability-metadata.json`（`foreign.downcalls`）：`utils-support-native-shm-queue` / `shm-queue-http` 的 FFM downcall 签名（`void*`/`jint`/`jlong`/`jshort`），原生镜像中执行 FFM 调用必需；
- `native-image.properties`：合并到最终原生镜像构建的推荐参数。

### 使用 Native Image 时的要求

1. **动态库可达**：`utils-support-native-video-codec` 通过 `System.loadLibrary("chua_native_video_codec")` 加载，
   构建原生镜像后需保证 `chua_native_video_codec.dll/.so/.dylib` 位于运行期 `java.library.path`；
2. **Foreign API**：`utils-support-native-shm-queue`、`utils-support-native-shm-queue-http` 使用 Panama FFM，
   Native Image 需启用原生访问：

   ```bash
   native-image --enable-native-access=ALL-UNNAMED -jar app.jar
   ```

   或 Maven 场景：`mvn -Pnative native:compile -Dnative.buildtools.build-args="--enable-native-access=ALL-UNNAMED"`

3. **NativeLoader 目录枚举限制**：`NativeLoader`/`NativeUtils` 依赖 `ClassLoader.getResources(native/<platform>)`
   做目录枚举，该方式在原生镜像中不可用；如需在 Native Image 下加载 classpath 内动态库，请改用
   `NativeUtils.load(libName, null)` 精确加载，并在应用侧运行 `native-image` tracing agent 补充反射元数据。

### 构建

```bash
mvn clean install
```

### Native 库交叉编译

预编译动态库位于各模块 `src/main/resources/native/<platform>/`，可分别按平台交叉编译：

| 平台 | 平台目录 | 构建脚本 | 指南 |
|------|----------|----------|------|
| Linux x86_64 | `linux-x86_64` | `build-linux.sh` | [BUILD-LINUX.md](BUILD-LINUX.md) |
| macOS (osxcross) | `darwin-aarch64` / `darwin-x86_64` | `build-macos.sh` | [BUILD-MACOS.md](BUILD-MACOS.md) |

### 非 Java 源码

`utils-support-parent-starter` 原则上保持纯 Java；`safetensors-starter` 的 `python_service/` 因是模块核心能力保留在原位。其它语言的服务源码放在本仓 `tools/python/`：

| 目录 | 来源 | 说明 |
|------|------|------|
| `tools/python/mage/` | 原 mage-starter `scripts/server.py` | Mage 自部署推理服务 |
| `tools/python/legacy/` | 原 openai-starter `fix_probe.py` | 历史补丁脚本，仅留档 |

macOS 示例（需 Linux 主机 + osxcross）：

```bash
export OSXCROSS_ROOT=/opt/osxcross
./build-macos.sh aarch64 x86_64   # Apple Silicon + Intel 双架构 dylib
```

## 测试覆盖

> 最新测试结果：2026-09-01，运行 `com.chua.test.NativeTestSuite`

| 模块 | 测试状态 | 说明 |
|------|---------|------|
| video-codec | ✅ 5/5 | h264/h265/h266 编码、H.264 解码、getVersion |
| datarecovery | ✅ 2/2 | scan (142 files), permanentDelete |
| filesearch | ✅ 2/2 | searchByName, getTree |
| metrics | ✅ 2/2 | poll (4396 chars), start/stop cycle |
| ffmpeg | ✅ 1/1 | h264Encode via bridge (348 bytes) |
| video-processor | ✅ 2/2 | isAvailable=true, version=1.0.0 |
| smb | ✅ 2/2 | dllLoaded + smb_start (port 1445) |
| sqlite | ✅ 2/2 | DLL load success |
| nmap | ✅ 5/5 | getVersion, isValidIp, port scan, resolve |
| headless | ⬜ 未测 | DLL 存在但为 C-style exports，无 JNI 符号 |
| cuda | ⬜ 未测 | 无 DLL，仅 CUDA 环境检测脚本 |
| filestorage | ⬜ 未测 | DLL 存在但为 C-style exports，无 JNI 符号 |
| imageopt | ✅ 由 CI 覆盖 | 四个平台各自跑 `native-imageopt.yml` 的 FFM 冒烟：deflate→JDK `Inflater` 字节级往返、量化→索引回查调色板、`ERR_TOO_SMALL` 契约、参数校验 |
| anydoc | ✅ 6/6 + CI | 本机 JDK 25 FFM 探针（`AnydocBridgeProbe`）：经 `NativeLoader` 抽取加载、version、RTF 字节自动探测、CSV 显式命名、文件路径转换、垃圾输入报错；CI 三腿另跑 ctypes 冒烟 |

**已测：23/23 PASS · 待桥接：headless、filestorage · 环境检测：cuda**

详细测试输出：`test-output/native_test_suite.txt`

### Java 8 JNA 绑定冒烟

`utils-support-native-filesearch-java8` 的 `FilesearchJnaBridgeSmoke` 只依赖本模块产物与
`jna-5.14.0.jar`，已在 Temurin **1.8.0_504** 上验证通过：库加载、`getVersion`、
`searchByName`、`getTree`、`searchBySize`、`searchByPath` 全部通过（`SMOKE OK`）。

```bash
javac --release 8 -encoding UTF-8 -cp "target/classes;.../jna-5.14.0.jar" \
  -d target/smoke src/smoke/java/FilesearchJnaBridgeSmoke.java
java -cp "target/classes;target/smoke;jna-5.14.0.jar;slf4j-api-1.7.36.jar" FilesearchJnaBridgeSmoke
```

## 发布

```bash
mvn deploy
```

目标仓库：`https://maven.pkg.github.com/CHTK001/utils-support-native-parent`
