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
| `NativeLinkSocket` | common `LinkSocket` 的跨平台实现：Linux `AF_PACKET`、Windows Npcap、macOS BPF；另提供 direct `ByteBuffer` 与批量收发入口 |
| `ArpScatterHostPrefilter` | `ScatterHostPrefilter` 的 `arp` SPI 实现：scatter route 候选 IP 的低成本 ARP 预过滤（只减不增、fail-open） |
| `RustLinkBridge` | JNI 声明与 `rust_link` 动态库加载（`NativeLoader`） |

## 平台

- **Linux**：Rust `rust_link` 使用 `AF_PACKET` + `SOCK_RAW` 绑定网卡收发完整以太网帧；需要 `root` 或 `CAP_NET_RAW`。接收用 `poll + recvmsg` 启用 `PACKET_AUXDATA`，可还原内核剥离的 802.1Q/802.1ad VLAN 标签（实测 0x8100 VLAN=100 PCP=3 回环通过）。`librust_link.so` 已入库 `src/main/resources/native/linux-x86_64/`。
- **Windows**：使用 Npcap 的 `wpcap.dll` 兼容 API，要求安装 Npcap；网卡名可传 Npcap `\\Device\\NPF_{GUID}` 或 JDK 网卡描述，缺库/权限不足时 `available=false`。
- **macOS**：使用 `/dev/bpf*`，绑定 `BIOCSETIF`，支持抓发原始帧和混杂模式；要求当前用户有 BPF 权限，设备不存在或不可访问时 `available=false`。
- **批量收发**：Linux 发送走 `sendmmsg`，接收优先启用 TPACKET_V3 `PACKET_RX_RING` 并向 caller buffer 批量拷出，ring 创建失败时回退 `poll + recvmsg`；Windows 运行期解析 Npcap send queue 四个符号，完整可用时队列发送，否则逐帧回退；macOS 每个批次只跨 JNI 一次、内核仍按每帧一次 BPF `write`。不同后端的“batch”不等于相同 PPS，也不代表 kernel zero-copy。
- **其它平台**：原始链路层帧明确返回 unsupported；纯 Java 对象在 common 模块，全平台可用。
- **Windows 邻居表（ARP 预过滤）**：`RustLinkBridge.neighborSupported()` 为 `true`，实现为「UDP 对候选地址各发一包触发 ARP 解析 → 读 `GetIpNetTable`」，只保留有真实 MAC 的条目，并把本机地址视为恒存在。本机 Windows 实测 `/24` 保留 104/254 候选、`MISSED=0`。`rust_link.dll` 已入库 `src/main/resources/native/windows-x86_64/`。
- **macOS 邻居表**：已实现 `sysctl(CTL_NET, PF_ROUTE, 0, AF_INET, NET_RT_FLAGS=2, RTF_LLINFO)` + `rt_msghdr2`/`sockaddr_dl` 解析，`neighborSupported()` 为 `true`；macOS 真机 smoke workflow 已提供，但本轮 GitHub macOS runner 三次排队均未分配（`runner_id=0`, `steps=[]`），故未声称实机通过；运行失败按 fail-open 处理。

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
        socket.send(frame); // 兼容入口；高吞吐场景可使用 socket.send(directByteBuffer)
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

# Rust（现有平台产物按 CI 回填；本地源码可执行 target check）
cd src/main/rust
cargo build --release
# 在 Linux/容器构建后，将对应 target/release 动态库回填 resources；Windows 运行期需要 Npcap，macOS 需要 /dev/bpf* 权限；Npcap 通过运行期动态符号解析接入
```

GitHub Actions：`.github/workflows/native-link.yml` 在 `ubuntu-22.04` 上构建 `linux-x86_64`，并用 `aarch64-linux-gnu-gcc` 交叉编译 `linux-aarch64`；校验 ELF 架构与 JNI 导出符号，在 x86_64 腿以 root/CAP_NET_RAW 运行 `src/smoke/java/.../RustLinkBridge.java` 的原始帧 + 802.1Q VLAN 回环冒烟，成功后产物可回填到 `build/link-native-artifacts` 分支。

## 边界

- 本模块只提供 native 实现与 ARP 预过滤；通用对象与门户归 common。LLDP、自定义协议载荷由调用方基于 common 门户构造，本模块不实现其它业务协议。
- `LinkSocket` 原生实现按平台选择 Linux AF_PACKET、Windows Npcap 或 macOS BPF；高吞吐路径使用 direct ByteBuffer，旧 `LinkFrame` API 保持兼容。batch 路径已有 Linux `sendmmsg`/TPACKET_V3 ring、Npcap queue 可用性探测与 BPF 批量 JNI 写；真实帧 PPS 仍须在各平台对应驱动/权限环境测量，不能与 HTTP QPS 混为一谈。
