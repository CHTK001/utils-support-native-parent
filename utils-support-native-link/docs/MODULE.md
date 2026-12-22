模块：utils-support-native-link｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-link｜构建：pom.xml｜最后更新：2026-12-22

## 1. 模块说明

- 一句话定位：common 的 `LinkSocket` 门户的 **native 实现**（Rust JNI `rust_link`）——`NativeLinkSocketProvider`（SPI `native`）+ `NativeLinkSocket` + ARP 主机预过滤；纯 Java 链路层对象（`LinkAddress` / `LinkEtherType` / `LinkVlanTag` / `LinkFrame` / `LinkDevice` / `LinkSocketOptions`）与门户 `LinkSocket` 已下沉 `utils-support-common-starter` 的 `com.chua.common.support.network.link`，本模块不重复实现。
- 依赖方向：上游 `utils-support-common-starter`（`LinkSocket` 门户 / `LinkSocketProvider` SPI / `NativeLoader` / `NativeUtils`）；下游无模块 POM 声明依赖，可由部署侧按坐标直接引用
- 边界：只做「原始帧 socket 的原生实现」与「基于该实现的一个具体协议实现」（ARP 主机预过滤，供 scatter route 候选筛选）；通用对象与门户归 common，本模块不重复；仍不实现抓包分析、路由与应用层连接，也不把 LLDP 等其它 L2 协议收进来；不依赖 Spring
- 装配入口：无 Spring 装配；`LinkSocket.isAvailable()` / `LinkSocket.open(LinkSocketOptions)` 经 `NativeServices.get(LinkSocketProvider)` 找到本模块的 `NativeLinkSocketProvider`（SPI `native`，索引 `META-INF/extensions/com.chua.common.support.network.link.LinkSocketProvider`）；JNI 为 `RustLinkBridge`；`ArpScatterHostPrefilter` 以 SPI 名 `arp` 登记
- 协作契约：`META-INF/extensions/com.chua.common.support.scatter.prefilter.ScatterHostPrefilter`（`arp=com.chua.link.support.ArpScatterHostPrefilter`）与 `META-INF/extensions/com.chua.common.support.network.link.LinkSocketProvider`（`native=com.chua.link.support.NativeLinkSocketProvider`）；调用方只依赖 common 门户，不 import 本模块实现类
- 协作契约（与相邻模块）：`ArpScatterHostPrefilter` 实现 `utils-support-common-starter` 的 `ScatterHostPrefilter` 门户，只作 scatter route 的**预过滤**（只减不增、fail-open）；ARP 帧由本模块用 `LinkSocket` 自行构造，不另设 native 模块

## 2. 功能矩阵

| 功能 | 状态 | 依据 |
| --- | --- | --- |
| MAC 地址值对象（解析/格式化/广播/组播/本地管理位） | 支持（归 common） | `com.chua.common.support.network.link.LinkAddress`；common `LinkFrameTest` 4/4 |
| 以太网 II 帧编解码 + 802.1Q/802.1ad VLAN 标签栈 | 支持（归 common） | common `LinkFrame.parse/toBytes`、`LinkVlanTag`、`LinkEtherType`；`LinkFrameTest` 往返断言 |
| 网卡枚举（名称/索引/MAC/MTU/状态） | 支持（归 common） | common `LinkDevice.list/find`；`LinkSocketPortalTest` 通过 |
| socket 风格原始帧门户（open/send/receive/setPromiscuous/close） | 支持 | common `LinkSocket` 门户 + 本模块 `NativeLinkSocketProvider`（SPI `native`）/ `NativeLinkSocket`；容器真机 `LINK_PORTAL_OK` |
| Linux `AF_PACKET` 原生实现 | 支持 | `src/main/rust/src/lib.rs`（`socket(AF_PACKET, SOCK_RAW|SOCK_CLOEXEC)`、bind、sendto、poll+recvmsg、PACKET_AUXDATA VLAN 还原、PACKET_ADD/DROP_MEMBERSHIP、PACKET_IGNORE_OUTGOING） |
| Windows / macOS 原始链路层帧 | 不支持 | 需要 Npcap/BPF 与提权，本模块诚实返回 unsupported（`isSupported=false`，`LinkSocket.open` 抛 IOException），不伪造 |
| **Windows 邻居表读取（ARP 预过滤用）** | **支持** | `src/main/rust/src/neighbor.rs` 直接 link `iphlpapi` 的 `GetIpNetTable`（零额外 crate）+ UDP 批量触发；解析 stride=24、`dwAddr` @16，只保留有真实 MAC 的条目；本机 Windows 实测 `MISSED=0 PASS`，保留 104/254 候选、单轮 801~2408ms |
| macOS 邻居表读取（ARP 预过滤用） | 支持 | `neighbor.rs` 用 `sysctl(NET_RT_FLAGS)` + `rt_msghdr2`/`sockaddr_dl` 解析；`neighborSupported()=true`；GitHub run `50962390072` 的 darwin-x86_64 / darwin-aarch64 交叉编译、Mach-O 架构与 JNI 导出校验均通过，macOS 真机未实测，运行失败按 fail-open 处理 |
| Windows `rust_link.dll` 预编译产物 | 支持 | `src/main/resources/native/windows-x86_64/rust_link.dll`（296448 字节）；同一 cdylib 在 Windows 上提供邻居表能力，原始帧能力仍如实报 unsupported |
| Linux `librust_link.so` 预编译产物 | 支持 | `src/main/resources/native/linux-x86_64/librust_link.so`（291280 字节，SHA256 `34CD89EF360FD7689AAF2B05A0EB9A3F96348F0C683B6FDFC85E6E47726FB69B`）；由 `192.168.200.200` 的 `mvn-build` 容器（Ubuntu 26.04 / rustc 1.93.1）执行 `cargo build --release` 产出 |
| Linux root/CAP_NET_RAW 帧收发回环 | 支持 | 容器内 root（`CapEff=00000000a80425fb`，`CAP_NET_RAW=true`）运行 `LinuxLinkLoopbackProbe`：`RAW_LOOPBACK_OK`（自定义 EtherType 0x88B5）、`VLAN_LOOPBACK_OK`（802.1Q TPID=0x8100 VLAN=100 PCP=3）、`CONVENIENCE_SEND_OK`、`TIMEOUT_OK`、`PROMISC_TOGGLE_OK`、`CLOSED_REJECT_OK`、`LIVE_LINK_OK` |
| GitHub Actions 五平台交叉编译（`native-link.yml`） | 支持 | run `50962390072`（commit `6ed1e76`）的 linux-x86_64 / linux-aarch64 / windows-x86_64 / darwin-x86_64 / darwin-aarch64 五个 job 全部 success；Mac 两腿使用 pip 安装的 `cargo-zigbuild 0.19.8` + `ziglang 0.17.1`，完成 `cargo zigbuild`、Mach-O 架构、9 个 JNI 导出符号与 artifact 上传；Linux/Windows 原有冒烟也通过。随后 run `50966836356` 与最终 push run `50970020263` 的 `commit_back` 回填均成功，分支 `build/link-native-artifacts` 当前五个平台资源齐全 |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| ScatterHostPrefilter 门户实现 | `arp` | `com.chua.link.support.ArpScatterHostPrefilter` | utils-support-native-link | 支持 | 见 `META-INF/extensions/com.chua.common.support.scatter.prefilter.ScatterHostPrefilter`；链路层不可用时 `available()=false`，遮蔽为空、fail-open |
| `com.chua.common.support.network.link.LinkSocketProvider` | `native` | `com.chua.link.support.NativeLinkSocketProvider` | utils-support-native-link | 支持 | `@Spi("native")` + `META-INF/extensions/com.chua.common.support.network.link.LinkSocketProvider`；`NativeServices.get(LinkSocketProvider.class)` 取用，容器真机 `AVAILABLE=true` → `PORTAL_LOOPBACK_OK` |

## 4. 任务：已完成

- ~~新增链路层通用对象与 socket 风格底层模块~~（2026-12-21，证据：`mvn -o test -Dmaven.test.skip=false -DskipTests=false` Tests run 8 / Failures 0 / Errors 0 / Skipped 0；`cargo build --release --offline` Windows stub EXIT=0；`cargo check --target x86_64-unknown-linux-gnu --offline` EXIT=0；BOM=0 / U+FFFD=0）
- ~~Linux `.so` 构建入库与 root/CAP_NET_RAW 回环验证~~（2026-12-21，证据：`192.168.200.200` 的 `mvn-build` 容器内 `cargo build --release` 产出 291280 字节 `librust_link.so`，已放入 `src/main/resources/native/linux-x86_64/`，SHA256 `34CD89EF360FD7689AAF2B05A0EB9A3F96348F0C683B6FDFC85E6E47726FB69B`；容器内 root `CAP_NET_RAW=true` 运行 `LinuxLinkLoopbackProbe`：`RAW_LOOPBACK_OK` / `VLAN_LOOPBACK_OK`（0x8100 VLAN=100）/ `CONVENIENCE_SEND_OK` / `TIMEOUT_OK` / `PROMISC_TOGGLE_OK` / `CLOSED_REJECT_OK` / `LIVE_LINK_OK`，`PROBE_EXIT=0`）
- ~~ARP 主机预过滤（`ArpScatterHostPrefilter`，SPI 名 `arp`）：scatter route 的候选筛选~~（2026-12-21，证据：**真机** `192.168.200.200` 的 `CAP_NET_RAW` 容器 + 2 个对端（同在 `172.18.0.0/16`）：`/24` 共 254 个候选，**ARP 预过滤 331ms → 保留 3 台**（网关 `172.18.0.1` + 对端 `.3`/`.4`），第二轮 321ms 稳定；同批全量 TCP 探活 **2421ms**；一致性 `MISSED=0`、`VERDICT=PASS`。单点收发另经 `LinkDiag` 确认：发出 28 字节 ARP request，收到 `op=2` reply 且源 IP/MAC 正确。**真机暴露并修复两个真实缺陷**：① `~0L << (32-prefix)` 未限 32 位，高 32 位带 1 导致所有同段地址判成「不同段」，`selectBinding` 返回 null、预过滤静默降级为 UNKNOWN（实测 6ms 空结果）→ 改为 `0xFFFFFFFFL & (...)`；② 原先用调用方传入的 `localSubnet` 做掩码，`/16` 网卡上跑 `/24` 请求会误判 → 改为一律用**本机网卡自己的前缀**。Windows/macOS 下 `available()=false`，1ms 返回 UNKNOWN，route 继续走纯 TCP）
- ~~ARP 预过滤 route 端到端复验（`scanPrefilter=none` vs `arp`）~~（2026-12-21，证据：同一 `CAP_NET_RAW` 容器、`172.18.0.0/24`、端口 19961，`RouteArpEndToEnd` 各 2 轮——`arp` **468ms / 324ms**，`none` **4863ms / 9314ms**（10~29 倍差）；`ArpKeptCheck` 两轮均 `kept=3 [172.18.0.1, 172.18.0.3, 172.18.0.4]`、`hasA=true hasB=true`（324/327ms），证明对端 IP 未被误剔。两配置 `members=1` 属预期：对端容器只跑 `sleep infinity`、没有 scatter 节点监听 19961，预过滤只筛候选 IP、不伪造节点。**单元测试** `ArpScatterHostPrefilterTest` 5/5 + 模块全量 13/13；并以「把掩码改回错误写法立即变红、恢复后转绿」验证该回归断言确实有效。**验证口径需 `clean test`**：只跑 `test` 会命中 `target/classes` 陈旧 class，出现「源码已修仍报错」假象（本轮实际踩到一次））
- ~~GitHub Actions 五平台交叉编译与 Mac 产物验证~~（2026-12-22，证据：GitHub run `50962390072` / commit `6ed1e76`；5/5 job success，darwin-x86_64 与 darwin-aarch64 均完成 `cargo zigbuild`、Mach-O 架构断言、9 个 JNI 导出符号断言与 artifact 上传；artifact 为 `darwin-x86_64-link` 166761B、`darwin-aarch64-link` 155673B；本轮 `commit_back=false`，未修改 main 资源）
- ~~GitHub Actions 五平台产物回填~~（2026-12-22，证据：run `50966836356` 与 `50970020263`；两轮均 5/5 构建 job success，回填 job success；`build/link-native-artifacts` 含 darwin-x86_64 / darwin-aarch64 / linux-x86_64 / linux-aarch64 / windows-x86_64 五个平台动态库）

## 5. 任务：进行中

- ~~LinkSocket 门户下沉 common（2026-12-21，证据：`com.chua.common.support.network.link` 新增门户、`LinkSocketProvider` SPI 与纯 Java 链路层对象；common `LinkFrameTest` 4/4 + `LinkSocketPortalTest` 4/4、install EXIT=0；native-link `mvn -o clean test` 9/9；容器真机 `LinkPortalProbe`：`AVAILABLE=true` → `NativeServices.get(LinkSocketProvider)` → `NativeLinkSocketProvider` → Rust JNI → `PORTAL_LOOPBACK_OK len=36` → `CLOSE_IDEMPOTENT_OK` → `LINK_PORTAL_OK`）~~

## 6. 任务：未完成

- 审阅并按需要把 `build/link-native-artifacts` 的五平台 native 产物合并到目标主线；回填分支已由 run `50966836356` / `50970020263` 生成并持续更新，当前主工作分支未自动合并该分支。
- macOS 邻居表需要在真实 macOS 主机上补一次 `neighborProbe` 运行验证；当前只有 Linux 交叉编译、Mach-O 架构、符号和 artifact 证据。
- Windows / macOS 原始链路层帧按设计不支持（需要 Npcap/BPF + 提权），不纳入 CI 构建。

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：`com.chua.link.support.LinkAddress`（MAC 值对象）、`LinkEtherType`（0x0800 ARP 等常量 + 名称/解析）、`LinkVlanTag`（TPID/VLAN ID/PCP/DEI）、`LinkFrame`（Ethernet II + VLAN 栈载荷，`parse`/`toBytes` 双向）、`LinkDevice`（`NetworkInterface` 网卡描述）、`LinkSocketOptions`（deviceName/etherType/promiscuous/readTimeoutMillis）、`LinkSocket`（`open`/`send`/`receive`/`setPromiscuous`/`close`，`AutoCloseable`）、`com.chua.link.support.bridge.RustLinkBridge`（JNI 声明 + `NativeLoader` 加载 `rust_link`）
- 当前有效口径：`LinkSocket` 打开时绑定网卡 + EtherType，`etherType=LinkEtherType.ALL(0x0003)` 接收全部帧；发送通过完整 `LinkFrame.toBytes()`，Linux `sendto` 的 `sockaddr_ll.sll_protocol` 使用帧头最外层 EtherType（VLAN 帧即 0x8100）；`receive` 用 `poll + recvmsg` 实现超时（Java `timeoutMillis=0` 映射为 `-1` 阻塞，`null` 表示超时），并启用 `PACKET_AUXDATA`：内核将 802.1Q/802.1ad 标签卸载为 skb 元数据后，从 `tpacket_auxdata.tp_vlan_tci/tp_vlan_tpid` 读取并在 `frame[12..]` 前重新拼回 4 字节 VLAN 头；`close()` 幂等（`AtomicLong` 置 -1），JNI 句柄编码高 32 位 ifindex + 低 32 位 fd、不跨 JNI 保存堆状态，避免并发 close 的 use-after-free
- 平台口径：Linux 上 `isSupported=true`，`socket(AF_PACKET, SOCK_RAW|SOCK_CLOEXEC, htons(protocol))`，需要 root/CAP_NET_RAW；Windows/macOS 的 JNI `openSocket`/`sendFrame`/`receiveFrame`/`setPromiscuous` 直接抛 `IOException`（`isSupported=false`）；`PACKET_IGNORE_OUTGOING` 为 best-effort（旧内核失败忽略，可能收到自己发出的帧）；`librust_link.so` 已入库 `src/main/resources/native/linux-x86_64/`
- 易踩坑：Linux `AF_PACKET` `sockaddr_ll.sll_protocol` 必须网络字节序；**不启用 `PACKET_AUXDATA` 时，内核会先把 802.1Q(0x8100)/802.1ad(0x88a8) 标签剥离成 skb 元数据，`SOCK_RAW` 收到的是去标签帧**（0x9100 旧 TPID 不会被内核 VLAN 逻辑剥离）——本模块已用 `recvmsg` 控制消息还原；`cmsghdr` 按 `sizeof(size_t)` 对齐、`tpacket_auxdata` 的 `tp_vlan_tci@16 / tp_vlan_tpid@18`；VLAN 帧 `sockaddr_ll.sll_protocol` 用外层 TPID；`recvmsg` 临时缓冲 65536 字节；JNI `convert_byte_array` 返回 `Vec<u8>`（jni 0.21）；Rust 不新增 libc crate（仅 `jni`）；容器 `mvn-build` 为 Ubuntu 26.04，已安装 rustc/cargo/gcc 1.93.1/15.2 用于构建 `.so`
- 最近一次大任务结论：2026-12-22 GitHub run `50962390072` 已验证 `native-link.yml` 五平台矩阵：Linux x86_64 / ARM64、Windows x86_64、macOS x86_64 / ARM64 全部 success。macOS 两腿在 Ubuntu 上通过 `cargo-zigbuild` + `ziglang 0.17.1` 产出并上传 Mach-O dylib，架构与 9 个 JNI 导出符号断言通过；Mac 真机运行未实测。Linux x86_64 仍通过 root/CAP_NET_RAW 原始帧与 VLAN 回环冒烟，Windows 邻居表冒烟通过。run `50966836356` 与 `50970020263` 回填均成功，`build/link-native-artifacts` 五个平台资源齐全；主线未自动合并，回填分支后续成功运行可继续更新。
