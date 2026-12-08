# utils-support-native-sysinformer-osgi-bundle

System Informer 采集能力的 **OSGi bundle 形态**。

## 定位

把 `utils-support-native-sysinformer`（Java 绑定 + 四平台动态库 + SPI 索引）打成一个可在
Apache Felix 里按坐标安装 / 升级 / 卸载的 bundle。

**本模块只做打包与 manifest，不复写任何实现**——Java 代码与动态库全部来自
`utils-support-native-sysinformer`。同一能力两份实现属于项目铁律里的 S0 违规。

## 为什么需要它

宿主（如 194 上的 monitor 后端）若要在**运行期**增减采集能力，需要把 native 采集打成
可装卸单元：

- 安装：`BundleManagerService.install("com.chua:utils-support-native-sysinformer-osgi-bundle:4.0.0.43")`
- 生效：bundle 进入 `ACTIVE` 后，`spring-support-osgi-starter` 的 `BundleSpiAutoPublisher`
  读取 bundle 内的 `META-INF/extensions/com.chua.common.support.nativeapi.SysInformerSpi`，
  实例化 `SysInformerSpiImpl` 并发布为 OSGi 服务 + 登记到宿主侧 `NativeServices`
- 卸载：bundle 停止 / 卸载 / 更新时按符号名反注册，`NativeServices.get(SysInformerSpi.class)`
  回到 `null`，上层自动走降级链（Windows → OSHI；Linux/macOS → metrics → OSHI）

## Manifest 关键项

| 头 | 值 | 说明 |
|---|---|---|
| `Bundle-SymbolicName` | `com.chua.native.sysinformer` | 装卸与反注册的键 |
| `Export-Package` | `com.chua.nativesysinformer.support` | 只导出绑定门面与 SPI 实现 |
| `Import-Package` | nativeapi / spi.annotations / utils / jackson / slf4j | 这些来自宿主 bundle，**不打进本 bundle**，避免同一契约两份类 |

### 为什么**不声明** `Bundle-NativeCode`

动态库由 `SysInformerNative` 用 `NativeLoader` 抽取到 `java.io.tmpdir/chua-native/sysinformer/`
后，经 `SymbolLookup.libraryLookup(路径)` 直接 dlopen，**不经过 OSGi 的 native code 解析链**。

声明该头只会引入匹配失败风险（Felix 的 `NativeLibraryClause`）：

- 子句侧只做归一化后比较，**能力侧**才把 `amd64` 归一成 `x86-64`；写成 `processor=amd64`
  在 Linux x86_64 上不匹配
- `osname` 是精确匹配语义：`normalizeOSName` 只识别到 `Windows 10`，`Windows 11` 落到兜底
  `win32`、`Windows Server 2019` 归一成 `windowsserver2019`，都不等于 `Windows10` / `WindowsServer`
- **非 `optional` 的 `Bundle-NativeCode`，只要没有任何子句匹配，Felix 会以解析失败拒绝安装**

删掉它后 bundle 在任何平台都能解析，库照常按路径加载；`native/` 目录仍随 bundle 分发。

## 依赖与运行前提

- 宿主需有 `spring-support-osgi-starter`（提供 `FelixOsgiLauncher` 与 SPI 自动发布）
- 宿主 classpath 需有 `utils-support-common-starter`（`SysInformerSpi` 契约、
  `NativeLoader`/`NativeUtils`、`@Spi` 注解）
- 动态库落点：默认 `java.io.tmpdir/chua-native/sysinformer/`；
  可用 `-Dchua.sysinformer.native.path=<目录>` 指向已平铺好动态库的目录
  （安全软件拦截大 dll 解压时的兜底路径）

## 两处为 OSGi 修正的加载逻辑

装 bundle 之前 `SysInformerNative` 有两处只在 flat classpath 成立、在 OSGi 下必坏的地方：

1. **资源查找用线程上下文类加载器**
   `NativeLoader` 默认取 `Thread.currentThread().getContextClassLoader()`。OSGi 里 TCCL 是
   框架 / 宿主的，不是 bundle 的，于是 `native/<platform>/` 资源在 bundle 内找不到，直接
   `UnsatisfiedLinkError: 未在 classpath 找到匹配 ... 的文件`。
   已改成 `.from(SysInformerNative.class.getClassLoader())` 显式绑定本类所在 bundle。

2. **符号解析用 `SymbolLookup.loaderLookup()`**
   它只查「与**调用方类加载器**关联」的本地库。`System.load` 发生在 common-starter 的
   类加载器名下，而 `SysInformerNative` 由 bundle 类加载器加载，两边不一致时符号一个都查
   不到（表现是 `符号未找到: sysinformer_call`）。
   已改成 `SymbolLookup.libraryLookup(库文件路径, Arena.ofShared())`：按路径直接打开，
   与类加载器无关，flat classpath 与 OSGi 两种形态都成立。

## 构建

```bash
# 先装被 unpack 的源制品
mvn -o install -DskipTests -pl utils-support-native-sysinformer
# 再打 bundle
mvn -o package -DskipTests -pl utils-support-native-sysinformer-osgi-bundle
```

产物：`target/utils-support-native-sysinformer-osgi-bundle-<version>.jar`

## 验收边界（未实测项必须如实标注）

| 项 | 状态 |
|---|---|
| bundle 结构与 manifest 头（符号名 / Export / Import / 条目集） | 已核对产物 |
| 两处加载逻辑修正的编译 | 已 `mvn -o install` 通过 |
| **真实 Felix 安装 → ACTIVE → `NativeServices` 可见 → 卸载后摘除** | **未实测**：本条需要把 bundle 装进 194 的 OSGi 框架（或本地 Felix 宿主）真跑，当前会话未启动该环境 |
| 四平台动态库随 bundle 分发 | 已在产物内核对（dll 3.2MB / so 1.6MB / 两个 dylib 各 1.1MB） |

未实测项不得写成「已通过」。
