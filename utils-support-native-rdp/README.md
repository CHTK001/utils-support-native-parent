# utils-support-native-rdp

RDP 远控桥接库。Java 侧不接入 Guacamole，通过 JNA 调用平台自研 C 扩展 `rdpj`（基于
FreeRDP 3.x），在主机侧连出到 RDP 服务器，远端桌面按帧推送给浏览器 Canvas，键鼠事件回传
文本帧。

本模块只保留 **最小动态库** `librdpj`（Windows 为静态链接的 `rdpj.dll`）和
`rdpj.index`。Linux/macOS 的 FreeRDP/OpenSSL/X11/ffmpeg 等运行库放在**同级资源制品**
`utils-support-resource-parent` 的 `utils-support-resource-rdp`，与本模块并列部署，
**不是本模块的 Maven 依赖**（resource 仓只放资源文件）。`RdpjBridge` 的解包逻辑不变：
仍按 `rdpj.index` 从 classpath 的 `native/rdp/<platform>/` 读取，运行库由同级制品
提供同名资源。

---

## 目录结构

```
utils-support-native-rdp/
├── build.sh                          # Linux/macOS 构建（gcc/clang，自动探测 pkg-config）
├── build.bat                         # Windows 构建（MSVC cl.exe，依赖 vcpkg）
├── pom.xml                           # jna + utils-support-common-starter（SPI 契约）
└── src/main
    ├── c/rdpj/
    │   ├── rdpj-win32.c              # 打出现行 rdpj.dll 的源码（Windows + FreeRDP 静态链接）
    │   ├── README-win32.md           # Windows 构建步骤与导出符号清单
    │   ├── rdpj.c                    # 跨平台设想版本（gcc，含 rdpj_status/rdpj_errno，未产出）
    │   └── rdpj.h                    # 与 rdpj.c 配套的头文件（注意：不是 DLL 的 ABI）
    ├── java/com/chua/nativerdp/support/
    │   └── RdpjBridge.java           # JNA 绑定 + classpath 解包/加载（与 DLL 的 ABI 一致）
    └── resources/native/rdp/
        ├── linux-x86_64/librdpj.so
        ├── darwin-aarch64/librdpj.dylib
        ├── darwin-x86_64/librdpj.dylib
        └── */rdpj.index               # 逐行列出需要解包的文件（含同级 resource 制品提供的运行库）
```

Linux/macOS 运行库（同级资源制品，非依赖）：

```text
utils-support-resource-parent/utils-support-resource-rdp
└── src/main/resources/native/rdp/<platform>/<FreeRDP/X11/ffmpeg/...>
```

## 加载方式

`RdpjBridge` 不直接 `System.loadLibrary`，按以下顺序解析：

1. 系统属性 `chua.rdpj.dir` 或环境变量 `CHUA_RDPJ_DIR` 指定的目录（目录内需有对应平台库文件）；
2. classpath 资源 `native/rdp/<platform>/`，按 `rdpj.index` 解包到
   `${java.io.tmpdir}/chua-rdpj/<platform>/`，再 `Native.load(绝对路径, Rdpj.class)`。
   Windows 走 `native/rdpj/win32-x86-64/`。

加载前会调用 `kernel32!SetDllDirectoryW` 把解包目录加入 DLL 搜索路径，方便替换版原生库
带上自己的依赖。加载失败不阻断 JVM 启动：`RdpjBridge.available()` 返回 `false`，
`instance()` 抛出带原因描述的 `IllegalStateException`，调用方据此拒绝 RDP 连接。

## 构建

需要 **FreeRDP 3.x 开发包**（`freerdp/freerdp.h` + `libfreerdp3.so/.lib/.dylib` + `winpr`）。

### Windows

产物 `rdpj.dll` 的完整构建步骤（MSYS2 mingw64 + FreeRDP 3.32.1 静态编译）见
`src/main/c/rdpj/README-win32.md`。要点是 `-D__STDC_NO_THREADS__=1`、`-DFREERDP_EXPORTS`、
静态链接 FreeRDP/WinPR/OpenSSL/zlib，最终只依赖 Windows 系统 DLL。

### Linux / macOS

`build.sh` 使用 `rdpj-win32.c`（WinPR 兼容层让同一份源码在 POSIX 上编译），
通过 pkg-config 探测 FreeRDP 3.x，输出
`src/main/resources/native/linux-x86_64/librdpj.so` /
`darwin-*/librdpj.dylib`。CI：`.github/workflows/native-rdp.yml`。

Linux 依赖 `freerdp3-dev`，macOS 依赖 `brew install freerdp`；产物默认动态链接
FreeRDP，部署机需具备对应的 `libfreerdp3` / `libfreerdp-client3` / `libwinpr3`。

### 清理

```bash
./build.sh --clean
```

## 通过 OSGi 安装

在仓库根目录执行 `mvn -pl utils-support-native-rdp -Posgi clean package -DskipTests`，
生成 `utils-support-native-rdp/target/utils-support-native-rdp-4.0.0.43-osgi.jar`。
在插件管理中上传这个带 `-osgi` 后缀的产物并启动，符号名为 `native-rdp-spi`。
普通 Maven 依赖仍使用原坐标，不使用此 classifier。

该 bundle 包含本模块的实现、原生资源与隔离的 JNA；不打包公共 SPI 契约，
由宿主提供 `RdpNativeSpi`。`META-INF/extensions` 索引用于宿主 OSGi SPI 发布器注册及撤销实现。
宿主只依赖 SPI 契约，RDP 的实现和原生资源通过该扩展包按需安装，不在宿主 POM 中加入
`utils-support-native-rdp`。本模块只使用基础 `jna`，不声明或嵌入未使用的 `jna-platform`；
Windows DLL 搜索目录设置由 `RdpjBridge` 内现有的最小 `Kernel32` 绑定完成。
宿主需要启用 `plugin.osgi.server.enabled`，并保留默认开启的 SPI 发布器。
宿主部署包必须包含 `HostSpiRegistryBridge` 及调用它的 `BundleSpiAutoPublisher`；
旧发布器只能让 shell 的 `invoke` 看到服务，业务侧 `NativeServices.get(...)` 仍会判定未部署。
重启后保留安装状态需配置 `plugin.osgi.storage-clean=none`，且存储目录必须保持不变。

安装验收应通过 OSGi shell 执行
`impls com.chua.common.support.nativeapi.RdpNativeSpi` 及
`invoke com.chua.common.support.nativeapi.RdpNativeSpi available`，后者应返回 `true`。
仅有 bundle 的 ACTIVE 状态不能证明原生库可用。停止或卸载后，宿主中的对应 SPI 服务应消失。
此插件提供 RDP 客户端能力；目标主机仍须有可访问的 RDP 服务和有效登录凭据。

## 帧约定（Java ↔ C）

Java 侧通过 `/ws/ms/server/terminal/rdp` 创建 WebSocket 连接后交互。

| 项 | 格式 |
|---|---|
| 视频帧 | 32 字节头（`uint32_t x8`：width/height/stride/bpp/x/y/cx/cy）+ 每行 stride 字节的 BGRA 扫描线（自底向上） |
| 鼠标 | 文本帧 `{"type":"mouse","x":..,"y":..,"button":..,"down":..}` |
| 键盘 | 文本帧 `{"type":"keyboard","keysym":..,"down":..}` （keysym 为 RDP 扫描码） |
| 屏幕 | 文本帧 `{"type":"resize","width":..,"height":..}` |

## 当前状态

- 已产出：Windows x86_64 的 `rdpj.dll`（静态链接 FreeRDP 3.32.1），随本模块 jar 分发；
  Linux x86_64 / macOS aarch64 由 GitHub Actions 构建 `librdpj.so` / `librdpj.dylib`。
- 已实现：C 源码（`rdpj-win32.c`，Windows/POSIX 共用）、JNA 桥接（`RdpjBridge`）、
  后端 WebSocket 处理器（`RdpDirectWebSocketHandler` 逐帧推送 + 键鼠回传 + 连接清理）
  + 直连页 `/ms/server/remote/rdp-direct.html`。
- macOS x86_64 暂无托管 Intel runner，CI 只做源码构建检查，未产出 dylib。

## 占位错误约定

前端连接时若 `rdpj_create()` 调失败（库未加载），后端通过 WS 文本帧返回 `{"c":"error","msg":"..."}`。
前端 `ScRdpDirectViewer` 将错误展示在画布上方的状态栏中。

## 依赖关系

```
utils-support-native-rdp 4.0.0.43
├── jna 5.19.1（基础桥接；无 jna-platform）
└── utils-support-common-starter（RdpNativeSpi 与 @Spi 契约）
```

Linux/macOS 运行库由同级资源制品 `utils-support-resource-rdp` 提供（并列部署，非依赖）。

使用方：`spring-support-parent-starter` 的 `spring-support-server-starter` 通过
`utils-support-common-starter` 中的 `RdpNativeSpi` 契约获取运行时实现，
不声明 RDP 实现的 Maven 依赖。OSGi 扩展包的版本由本仓父 POM 管理。
