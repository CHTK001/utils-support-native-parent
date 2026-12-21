# utils-support-native-link

链路层（Ethernet L2）通用对象封装 + socket 风格原始帧收发底层。

## 能力

| 类 | 说明 |
| --- | --- |
| `LinkAddress` | 不可变 MAC 地址值对象：支持 `aa:bb:cc:dd:ee:ff` / `aa-bb-..` / `aabb.ccdd.eeff` / 连续 12 位 hex；广播/组播/本地管理位判断 |
| `LinkEtherType` | EtherType 常量与名称/解析（IPv4、ARP、VLAN、IPv6、LLDP、QinQ 等，`ALL=0x0003`） |
| `LinkVlanTag` | 802.1Q / 802.1ad VLAN 标签（TPID、VLAN ID、PCP、DEI）与 TCI 编解码 |
| `LinkFrame` | 以太网 II 帧通用对象：目的/源 MAC、EtherType、VLAN 标签栈、载荷；`parse(byte[])` / `toBytes()` 双向，载荷防御性拷贝 |
| `LinkDevice` | 链路层网卡描述（名称/索引/MAC/MTU/状态/虚拟网卡），`list()` / `find(name)` |
| `LinkSocketOptions` | `LinkSocket` 打开参数（deviceName、etherType、promiscuous、readTimeoutMillis） |
| `LinkSocket` | 类似 socket 的底层：`open` / `send` / `receive` / `setPromiscuous` / `close`（`AutoCloseable`） |
| `RustLinkBridge` | JNI 声明与 `rust_link` 动态库加载（`NativeLoader`） |

## 平台

- **Linux**：Rust `rust_link` 使用 `AF_PACKET` + `SOCK_RAW` 绑定网卡收发完整以太网帧；需要 `root` 或 `CAP_NET_RAW`。接收用 `poll + recvmsg` 启用 `PACKET_AUXDATA`，可还原内核剥离的 802.1Q/802.1ad VLAN 标签（实测 0x8100 VLAN=100 PCP=3 回环通过）。`librust_link.so` 已入库 `src/main/resources/native/linux-x86_64/`。
- **Windows / macOS**：原始链路层帧不可用——`LinkSocket.isAvailable()` 为 `false`，`LinkSocket.open(...)` 抛出可读 `IOException`（需要 Npcap/BPF 与提权，本模块不伪造）；`LinkAddress` / `LinkFrame` / `LinkVlanTag` / `LinkDevice` 等纯 Java 对象仍全平台可用。
- **Windows 邻居表（ARP 预过滤）**：`RustLinkBridge.neighborSupported()` 为 `true`。实现为「UDP 对候选地址各发一包触发 ARP 解析 → 读 `GetIpNetTable`」，只保留有真实 MAC 的条目，并把本机地址视为恒存在（邻居表不记录自身）。本机 Windows 实测 `/24` 保留 104/254 候选、`MISSED=0`。`rust_link.dll` 已入库 `src/main/resources/native/windows-x86_64/`。
- **macOS 邻居表**：尚未实现（需 `sysctl(NET_RT_FLAGS)` + sockaddr 解析），`neighborSupported()` 为 `false`，预过滤按 fail-open 处理。

## 示例

```java
LinkFrame frame = new LinkFrame(
        LinkAddress.BROADCAST,
        LinkAddress.parse("02:11:22:33:44:55"),
        LinkEtherType.ARP,
        arpPayload);
byte[] wire = frame.toBytes();
LinkFrame parsed = LinkFrame.parse(wire);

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

GitHub Actions：`.github/workflows/native-link.yml` 在 `ubuntu-22.04` 上构建 `linux-x86_64`，并用 `aarch64-linux-gnu-gcc` 交叉编译 `linux-aarch64`；校验 ELF 架构与 7 个 JNI 导出符号，在 x86_64 腿以 root/CAP_NET_RAW 运行 `src/smoke/java/.../RustLinkBridge.java` 的原始帧 + 802.1Q VLAN 回环冒烟，成功后产物可回填到 `build/link-native-artifacts` 分支。

## 边界

- 只提供通用链路层对象与原始帧 socket；ARP/LLDP/自定义协议载荷由调用方构造，不实现业务协议。
- `LinkSocket` 当前只支持 Linux 真机收发；本机 Windows 可直接运行 `LinkFrame` 编解码与 `LinkDevice` 枚举单测。
