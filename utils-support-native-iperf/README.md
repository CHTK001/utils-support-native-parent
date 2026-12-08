# utils-support-native-iperf

网络测速原生封装：**libiperf 3.x + JNA**，对外提供 `SpeedTestProvider` SPI（契约在
`com.chua.common.support.nativeapi`）。

## 能力

- 以 iperf 客户端身份对一组目标发起测量（上行 / 下行），并发执行；
- 单次调用同步返回逐目标吞吐（bit/s）、抖动（ms）与丢包率（%）；
- 能力缺失（未构建 / 未部署原生库）时 `NativeServices.get(SpeedTestProvider.class)` 返回 `null`，调用方降级。

## 使用

```java
SpeedTestProvider provider = NativeServices.get(SpeedTestProvider.class);
if (provider != null) {
    SpeedTestReport report = provider.measure(new SpeedTestRequest(
            List.of(new SpeedTestTarget("192.168.1.100", 5201, "内网网关", "LAN",
                    SpeedTestTarget.TargetType.LAN)),
            Duration.ofSeconds(10), SpeedTestDirection.UP, SpeedTestMode.PER_IP, 2));
}
```

SPI 名：`native`（`@Spi("native")`），索引
`META-INF/extensions/com.chua.common.support.nativeapi.SpeedTestProvider`。

## 原生库

`chuaiperf` 桥源码在 `src/main/c/iperf/`，包装 `iperf_api.h` 编程接口
（`iperf_new_test` / `iperf_defaults` / `iperf_run_client`），要求 **iperf ≥ 3.9**（`iperf_set_test_server_host` 自 3.9 加入，推荐 3.16 头文件）。

```bash
./build.sh                 # 自动下载 iperf 3.16 源码后构建当前平台
./build.sh linux x86_64    # 指定平台（CI 矩阵用法）
./build.sh darwin aarch64  # macOS 交叉编译（clang -arch arm64）
./build.sh --iperf /path   # 使用已有 checkout（离线）
./build.sh --clean         # 清理已生成的 native 产物
```

Windows 产物由 mingw 交叉编译（`x86_64-w64-mingw32-gcc`，CI 在 Linux
runner 上执行）：iperf 的 POSIX 源码无法过 MSVC，mingw 自带 pthread 与
winsock 头；本地 Windows 开发可用 MSYS2 后再跑同一脚本。

产物（静态链接 iperf 源码后只导出两个 C 符号）：

| 平台 | 产物 |
| --- | --- |
| Windows x64 | `src/main/resources/native/win32-x86_64/chuaiperf.dll` |
| Linux x64 | `src/main/resources/native/linux-x86_64/libchuaiperf.so` |
| macOS | `src/main/resources/native/darwin-<arch>/libchuaiperf.dylib` |

库定位顺序：`chua.iperf.dir` 系统属性 → `CHUA_IPERF_DIR` 环境变量 → classpath 解包。

**当前仓库未提交任何二进制**（native 产物由 CI 按仓库口径从 `build/<模块>-native-artifacts` 分支回填）；在回填前本模块能力按缺失降级，属预期状态。

## 已知边界

- 服务器端须运行 iperf3（默认端口 5201）；本桥只做客户端侧发起（下行 = 客户端请求反向模式）。
- `chua_iperf_run` 内部串行测量（Java 侧并发调度，native 锁保护），同一进程不会同时跑两个 iperf test。
- 抖动 / 丢包取 iperf3 客户端汇总统计；服务器不支持或未启用统计时为 0。