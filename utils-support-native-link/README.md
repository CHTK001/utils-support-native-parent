# utils-support-native-link

common 的 `LinkSocket` 门户的 native 实现（Rust `rust_link` JNI）+ ARP 主机预过滤。

链路层通用对象（`LinkAddress` / `LinkEtherType` / `LinkVlanTag` / `LinkFrame` / `LinkDevice` /
`LinkSocketOptions`）与门户 `LinkSocket` 位于 `utils-support-common-starter` 的
`com.chua.common.support.network.link`；本模块只通过 `LinkSocketProvider` SPI（别名 `native`）
提供原生实现，不重复实现门户与对象。

## 能力

| 类 | 说明 |
| --- | --- |
| `NativeLinkSocketProvider` | `LinkSocketProvider` 的 `native` SPI 实现（`META-INF/extensions/com.chua.common.support.network.link.LinkSocketProvider`），经 `NativeServices.get` 取用 |
| `NativeLinkSocket` | common `LinkSocket` 的 Linux `AF_PACKET` 实现：`open` / `send` / `receive` / `setPromiscuous` / `close` |
| `ArpScatterHostPrefilter` | `ScatterHostPrefilter` 的 `arp` SPI 实现：scatter route 候选 IP 的低成本 ARP 预过滤（只减不增、fail-open） |
| `RustLinkBridge` | JNI 声明与 `rust_link` 动态库加载（`NativeLoader`） |

## 平台

- **Linux**：Rust `rust_link` 使用 `AF_PACKET` + `SOCK_RAW` 绑定网卡收发完整以太网帧；需要 `root` 或 `CAP_NET_RAW`。接收用 `poll + recvmsg` 启用 `PACKET_AUXDATA`，可还原内核剥离的 802.1Q/802.1ad VLAN 标签（实测 0x8100 VLAN=100 PCP=3 回环通过）。`librust_link.so` 已入库 `src/main/resources/native/linux-x86_64/`。
- **Windows / macOS**：原始链路层帧不可用——门户 `LinkSocket.isAvailable()` 为 `false`，`LinkSocket.open(...)` 抛出可读 `IOException`（需要 Npcap/BPF 与提权，本模块不伪造）；纯 Java 对象在 common 模块，全平台可用。
- **Windows 邻居表（ARP 预过滤）**：`RustLinkBridge.neighborSupported()` 为 `true`，实现为「UDP 对候选地址各发一包触发 ARP 解析 → 读 `GetIpNetTable`」，只保留有真实 MAC 的条目，并把本机地址视为恒存在。本机 Windows 实测 `/24` 保留 104/254 候选、`MISSED=0`。`rust_link.dll` 已入库 `src/main/resources/native/windows-x86_64/`。
- **macOS 邻居表（ARP 预过滤）**：已实现 `sysctl(CTL_NET, PF_ROUTE, 0, AF_INET, NET_RT_FLAGS, RTF_LLINFO)` + `rt_msghdr2`/`sockaddr_dl` 解析，`neighborSupported()` 为 `true`；macOS 真机尚未运行实测，调用失败仍按 fail-open 处理。GitHub Actions run `50962390072` 已在 Linux 上用 Zig 交叉编译并通过 Mach-O x86_64/arm64 架构与 JNI 导出符号校验。

## 示例（只依赖 common 门户）

```java
import com.chua.common.support.network.link.*;

LinkFrame frame = new LinkFrame(
        LinkAddress.BROADCAST,
        LinkAddress.parse("02:11:22:33:44:55"),
        LinkEtherType.ARP,
        arpPayload);
byte[] wire = frame.toBytes();
LinkFrame parsed = LinkFrame.parse(wire);

if (LinkSocket.isAvailable()) {
    try (LinkSocket socket = LinkSocket.open(LinkSocketOptions.builder()
            .deviceName("eth0")
            .etherType(LinkEtherType.ARP)
            .promiscuous(false)
            .readTimeoutMillis(1000)
            .build())) {
        socket.send(frame);
        LinkFrame reply = socket.receive(); // 超时返回 null
        if (reply != null) {
            System.out.println(reply);
        }
    }
}
```

## 构建

```bash
# Java（JDK 25）
mvn -o test -Dmaven.test.skip=false -DskipTests=false

# Rust（Linux 产物已入库：src/main/resources/native/linux-x86_64/librust_link.so）
cd src/main/rust
cargo build --release
# 在 Linux/容器（如 192.168.200.200 的 mvn-build）构建，将 target/release/librust_link.so 放回 resources；Windows 构建只得到 unsupported stub
```

GitHub Actions：`.github/workflows/native-link.yml` 在 `ubuntu-22.04` 上构建 `linux-x86_64`，用 `aarch64-linux-gnu-gcc` 交叉编译 `linux-aarch64`，并用 `cargo-zigbuild` + `ziglang 0.17.1` 交叉编译 `darwin-x86_64` / `darwin-aarch64`；校验五平台架构与 9 个 JNI 导出符号，在 Linux x86_64 腿以 root/CAP_NET_RAW 运行 `src/smoke/java/.../RustLinkBridge.java` 的原始帧 + 802.1Q VLAN 回环冒烟。run `50962390072` 五个构建 job 全部成功，run `50966836356` 与最终 push run `50970020263` 的回填 job 均成功，`build/link-native-artifacts` 当前含五个平台动态库；该分支由后续成功运行继续更新，不把单次提交 SHA 固定写入文档。Mac 真机运行冒烟按设计未执行。

## 边界

- 本模块只提供 native 实现与 ARP 预过滤；通用对象与门户归 common。LLDP、自定义协议载荷由调用方基于 common 门户构造，本模块不实现其它业务协议。
- `LinkSocket` 原生实现当前只支持 Linux 真机收发；Windows 仅邻居表能力可用。
