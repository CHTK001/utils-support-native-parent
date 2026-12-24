模块：utils-support-native-link｜仓库：utils-support-native-parent｜路径：utils-support-native-parent/utils-support-native-link｜构建：pom.xml｜最后更新：2026-12-24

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
| Windows Npcap 原始链路层帧 | 支持（需外部 Npcap） | Rust `windows` 后端动态查找 `wpcap.dll`，通过 pcap API 收发；未安装或权限不足时降级 `available=false` |
| macOS BPF 原始链路层帧 | 支持（需 BPF 权限） | Rust `macos` 后端打开 `/dev/bpf*`，`BIOCSETIF` 绑定、`read/write` 收发、`BIOCPROMISC` 混杂；权限不足时降级 |
| direct ByteBuffer 原始帧热路径 | 支持 | `LinkSocket#send(ByteBuffer)` / `receive(ByteBuffer,int)` 与 `receiveBatch`；native-link 通过 JNI `GetDirectBufferAddress` 直写，旧 `LinkFrame` 入口保留 |
| Linux raw-frame 批量发送与接收 | 支持（代码/交叉编译，真机待复测） | `lib.rs` 使用 `sendmmsg` 和 TPACKET_V3 `PACKET_RX_RING`，ring 初始化失败回退 `poll + recvmsg`；Rust Linux target check 通过 |
| Windows Npcap send queue | 支持（动态可选） | `windows.rs` 运行期解析 `pcap_sendqueue_alloc/queue/transmit/destroy`；完整符号存在时队列发送，否则逐帧回退；Windows target check 通过 |
| macOS BPF 批量写 | 支持（JNI 批次；系统调用仍逐帧） | `macos.rs` 一次 JNI 处理整个 batch、对每帧执行 BPF `write`；BPF 后端没有单调用多帧语义；macOS target check 通过 |
| **Windows 邻居表读取（ARP 预过滤用）** | **支持** | `src/main/rust/src/neighbor.rs` 直接 link `iphlpapi` 的 `GetIpNetTable`（零额外 crate）+ UDP 批量触发；解析 stride=24、`dwAddr` @16，只保留有真实 MAC 的条目；本机 Windows 实测 `MISSED=0 PASS`，保留 104/254 候选、单轮 801~2408ms |
| macOS 邻居表读取（ARP 预过滤用） | 支持 | `neighbor.rs` 使用 `sysctl(NET_RT_FLAGS=2)` + `rt_msghdr2` / `sockaddr_dl`；`neighborSupported()=true`。独立 `native-link-macos-smoke.yml` 已提供真实 runner smoke，但本轮三次均因 GitHub runner 未分配（`runner_id=0`, `steps=[]`）取消，未形成实机通过证据，失败时 fail-open |
| Windows `rust_link.dll` 预编译产物 | 支持 | `src/main/resources/native/windows-x86_64/rust_link.dll`；运行期动态解析 Npcap `wpcap.dll` 提供原始帧，未安装 Npcap 时只提供邻居表能力 |
| Linux `librust_link.so` 预编译产物 | 支持 | `src/main/resources/native/linux-x86_64/librust_link.so`（291280 字节，SHA256 `34CD89EF360FD7689AAF2B05A0EB9A3F96348F0C683B6FDFC85E6E47726FB69B`）；由 `192.168.200.200` 的 `mvn-build` 容器（Ubuntu 26.04 / rustc 1.93.1）执行 `cargo build --release` 产出 |
| Linux root/CAP_NET_RAW 帧收发回环 | 支持 | 容器内 root（`CapEff=00000000a80425fb`，`CAP_NET_RAW=true`）运行 `LinuxLinkLoopbackProbe`：`RAW_LOOPBACK_OK`（自定义 EtherType 0x88B5）、`VLAN_LOOPBACK_OK`（802.1Q TPID=0x8100 VLAN=100 PCP=3）、`CONVENIENCE_SEND_OK`、`TIMEOUT_OK`、`PROMISC_TOGGLE_OK`、`CLOSED_REJECT_OK`、`LIVE_LINK_OK` |
| GitHub Actions 五平台构建与回填（`native-link.yml`） | 支持 | 主线 run `51035487383` 五平台 build 与回填成功；macOS ARM64 runtime smoke 由独立 `native-link-macos-smoke.yml` 负责，本轮 runner 队列未分配，未影响五平台产物交付 |

## 3. SPI 支持矩阵

| SPI 接口 | 别名 | 实现类 | 所在模块 | 状态 | 依据 |
| --- | --- | --- | --- | --- | --- |
| ScatterHostPrefilter 门户实现 | `arp` | `com.chua.link.support.ArpScatterHostPrefilter` | utils-support-native-link | 支持 | 见 `META-INF/extensions/com.chua.common.support.scatter.prefilter.ScatterHostPrefilter`；链路层不可用时 `available()=false`，遮蔽为空、fail-open |
| `com.chua.common.support.network.link.LinkSocketProvider` | `native` | `com.chua.link.support.NativeLinkSocketProvider` | utils-support-native-link | 支持 | `@Spi("native")` + `META-INF/extensions/com.chua.common.support.network.link.LinkSocketProvider`；`NativeServices.get(LinkSocketProvider.class)` 取用，容器真机 `AVAILABLE=true` → `PORTAL_LOOPBACK_OK` |

## 4. 任务：已完成

- ~~LinkSocket 第一阶段全平台后端与 direct ByteBuffer 热路径~~（2026-12-24，证据：common raw/direct/batch API 与 wire direct encode/decode；native-link Linux AF_PACKET、Windows Npcap 动态后端、macOS BPF 后端源码完成；Rust 三目标 target check、Java compile、`LinkFrameTest` 5/5、`LinkSocketTest` 2/2、源码 `@Test` 计数 5/2、编码检查通过。Windows Npcap/macOS BPF 真机回环待对应环境）~~
- ~~LinkSocket 第二阶段批量收发源码实现~~（2026-12-24，证据：common `receiveBatch(ByteBuffer,int[],int)` 兼容门户；Linux `sendmmsg` + TPACKET_V3 `PACKET_RX_RING` + ring 失败回退，Windows Npcap send queue 动态四符号解析与逐帧回退，macOS BPF 多记录 pending 解析与一次 JNI 批处理；新增 `receiveBatchDirect` JNI 导出；Rust 三目标 target check、common/native-link compile、`LinkFrameTest` 5/5、`LinkSocketTest` 2/2、源码 `@Test` 计数 5/2、BOM/U+FFFD/diff-check 通过）~~

- ~~新增链路层通用对象与 socket 风格底层模块~~（2026-12-21，证据：`mvn -o test -Dmaven.test.skip=false -DskipTests=false` Tests run 8 / Failures 0 / Errors 0 / Skipped 0；`cargo build --release --offline` Windows stub EXIT=0；`cargo check --target x86_64-unknown-linux-gnu --offline` EXIT=0；BOM=0 / U+FFFD=0）
- ~~Linux `.so` 构建入库与 root/CAP_NET_RAW 回环验证~~（2026-12-21，证据：`192.168.200.200` 的 `mvn-build` 容器内 `cargo build --release` 产出 291280 字节 `librust_link.so`，已放入 `src/main/resources/native/linux-x86_64/`，SHA256 `34CD89EF360FD7689AAF2B05A0EB9A3F96348F0C683B6FDFC85E6E47726FB69B`；容器内 root `CAP_NET_RAW=true` 运行 `LinuxLinkLoopbackProbe`：`RAW_LOOPBACK_OK` / `VLAN_LOOPBACK_OK`（0x8100 VLAN=100）/ `CONVENIENCE_SEND_OK` / `TIMEOUT_OK` / `PROMISC_TOGGLE_OK` / `CLOSED_REJECT_OK` / `LIVE_LINK_OK`，`PROBE_EXIT=0`）
- ~~ARP 主机预过滤（`ArpScatterHostPrefilter`，SPI 名 `arp`）：scatter route 的候选筛选~~（2026-12-21，证据：**真机** `192.168.200.200` 的 `CAP_NET_RAW` 容器 + 2 个对端（同在 `172.18.0.0/16`）：`/24` 共 254 个候选，**ARP 预过滤 331ms → 保留 3 台**（网关 `172.18.0.1` + 对端 `.3`/`.4`），第二轮 321ms 稳定；同批全量 TCP 探活 **2421ms**；一致性 `MISSED=0`、`VERDICT=PASS`。单点收发另经 `LinkDiag` 确认：发出 28 字节 ARP request，收到 `op=2` reply 且源 IP/MAC 正确。**真机暴露并修复两个真实缺陷**：① `~0L << (32-prefix)` 未限 32 位，高 32 位带 1 导致所有同段地址判成「不同段」，`selectBinding` 返回 null、预过滤静默降级为 UNKNOWN（实测 6ms 空结果）→ 改为 `0xFFFFFFFFL & (...)`；② 原先用调用方传入的 `localSubnet` 做掩码，`/16` 网卡上跑 `/24` 请求会误判 → 改为一律用**本机网卡自己的前缀**。Windows/macOS 下 `available()=false`，1ms 返回 UNKNOWN，route 继续走纯 TCP）
- ~~ARP 预过滤 route 端到端复验（`scanPrefilter=none` vs `arp`）~~（2026-12-21，证据：同一 `CAP_NET_RAW` 容器、`172.18.0.0/24`、端口 19961，`RouteArpEndToEnd` 各 2 轮——`arp` **468ms / 324ms**，`none` **4863ms / 9314ms**（10~29 倍差）；`ArpKeptCheck` 两轮均 `kept=3 [172.18.0.1, 172.18.0.3, 172.18.0.4]`、`hasA=true hasB=true`（324/327ms），证明对端 IP 未被误剔。两配置 `members=1` 属预期：对端容器只跑 `sleep infinity`、没有 scatter 节点监听 19961，预过滤只筛候选 IP、不伪造节点。**单元测试** `ArpScatterHostPrefilterTest` 5/5 + 模块全量 13/13；并以「把掩码改回错误写法立即变红、恢复后转绿」验证该回归断言确实有效。**验证口径需 `clean test`**：只跑 `test` 会命中 `target/classes` 陈旧 class，出现「源码已修仍报错」假象（本轮实际踩到一次））

## 5. 任务：进行中

- Windows Npcap/macOS BPF 真机 smoke 与新版 native 资源回填（2026-12-24）：源码阶段已完成；待对应驱动/权限环境运行真实 raw-frame 回环，并由 `native-link.yml` 重新构建、校验 JNI 导出后回填平台资源。

- ~~五平台 native 生产交付~~（2026-12-22，证据：主线 `native-link.yml` 五平台 build 与 artifact backfill success；macOS `NET_RT_FLAGS` 修复已入主线，独立 runtime smoke 因 runner 队列未分配未形成通过证据）

- ~~LinkSocket 门户下沉 common（2026-12-21，证据：`com.chua.common.support.network.link` 新增门户、`LinkSocketProvider` SPI 与纯 Java 链路层对象；common `LinkFrameTest` 4/4 + `LinkSocketPortalTest` 4/4、install EXIT=0；native-link `mvn -o clean test` 9/9；容器真机 `LinkPortalProbe`：`AVAILABLE=true` → `NativeServices.get(LinkSocketProvider)` → `NativeLinkSocketProvider` → Rust JNI → `PORTAL_LOOPBACK_OK len=36` → `CLOSE_IDEMPOTENT_OK` → `LINK_PORTAL_OK`）~~

## 6. 任务：未完成

- Linux x86_64 raw smoke 在 run `51593762239` 已通过自定义帧、VLAN、batch、混杂模式和残帧排空；最后仍被 `ETH_P_ALL` socket 收到的 74 字节 runner 背景帧误判为 timeout 失败。现改用无生产者的专用 EtherType `0x88B8` socket 做 timeout 断言。
- macOS BPF runtime 在 run `51593762239` 已越过固定 buffer 的 `errno=22`，当前失败为 BPF 记录边界解析；XNU 的 `bpf_hdr` 在 LP64 下 C `sizeof` 含尾部 padding，`bh_hdrlen` 最小有效值为 18。解析现按 XNU 字段偏移读取 `caplen@8` / `hdrlen@16`，不再拿 `sizeof(libc::bpf_hdr)` 判边界。
- Windows x86_64 build/Npcap job 与 Linux aarch64、Darwin cross builds 在 run `51590601297` 成功；Linux raw 与 macOS BPF runtime 的代码修复待下一轮复验，Java compile 仍因公开 annotation 未给出具体编译日志而未定性，PPS ABBA 与 native artifact backfill 尚未形成通过证据。
- 当前待推送 worktree：`D:\ch\project\temp\native-link-push-final-20261224`；远端仍为 `8046424`，本地 `dbe93e0` 已完成 BPF 固定 buffer 修复，另有 Linux smoke 收尾窗口调整待提交；GitHub 443 与本机 7897 代理均不可用。

- macOS ARM64 真机 smoke 仍待 GitHub 分配 macOS runner 后手动复跑；代码实现和五平台产物已完成，调用失败保持 fail-open。
- Windows 需要外部 Npcap，macOS 需要可访问 `/dev/bpf*`；缺少驱动或权限时保持 `available=false`，不伪造能力。

## 7. 上下文说明（大任务后必更新）

- 关键类/入口：`com.chua.link.support.LinkAddress`（MAC 值对象）、`LinkEtherType`（0x0800 ARP 等常量 + 名称/解析）、`LinkVlanTag`（TPID/VLAN ID/PCP/DEI）、`LinkFrame`（Ethernet II + VLAN 栈载荷，`parse`/`toBytes` 双向）、`LinkDevice`（`NetworkInterface` 网卡描述）、`LinkSocketOptions`（deviceName/etherType/promiscuous/readTimeoutMillis）、`LinkSocket`（`open`/`send`/`receive`/`setPromiscuous`/`close`，`AutoCloseable`）、`com.chua.link.support.bridge.RustLinkBridge`（JNI 声明 + `NativeLoader` 加载 `rust_link`）
- 当前有效口径：`LinkSocket` 打开时绑定网卡 + EtherType，`etherType=LinkEtherType.ALL(0x0003)` 接收全部帧；发送通过完整 `LinkFrame.toBytes()`，Linux 单帧 `sendto` 与 batch `sendmmsg` 的 `sockaddr_ll.sll_protocol` 使用帧头最外层 EtherType；Linux 接收优先使用 TPACKET_V3 ring，失败回退 `poll + recvmsg`，ring 由受保护注册表持有且 close 会先摘除/关闭 fd，再等待最后一个引用释放 mmap；`receiveBatch` 把帧紧密写入 caller buffer，并用 lengths 分隔；VLAN 元数据按 `tp_vlan_tci/tp_vlan_tpid` 还原；Windows Npcap queue 及 macOS BPF pending record 也有同一 lengths 契约；Java `timeoutMillis=0` 仍映射为阻塞语义；`close()` 幂等（`AtomicLong` 置 -1），Linux JNI 句柄保持高 32 位 ifindex + 低 32 位 fd
- 平台口径：Linux 上 `isSupported=true`，`socket(AF_PACKET, SOCK_RAW|SOCK_CLOEXEC, htons(protocol))` 需要 root/CAP_NET_RAW；Windows 运行期动态解析 Npcap `wpcap.dll`，macOS 打开 `/dev/bpf*`，缺少驱动/设备/权限时 `isSupported=false` 并由门户抛可读 `IOException`；`PACKET_IGNORE_OUTGOING` 为 best-effort（旧内核失败忽略，可能收到自己发出的帧）；`librust_link.so` 已入库 `src/main/resources/native/linux-x86_64/`
- 易踩坑：Linux `AF_PACKET` `sockaddr_ll.sll_protocol` 必须网络字节序；**不启用 `PACKET_AUXDATA` 时，内核会先把 802.1Q(0x8100)/802.1ad(0x88a8) 标签剥离成 skb 元数据，`SOCK_RAW` 收到的是去标签帧**（0x9100 旧 TPID 不会被内核 VLAN 逻辑剥离）——本模块已用 `recvmsg` 控制消息还原；`cmsghdr` 按 `sizeof(size_t)` 对齐、`tpacket_auxdata` 的 `tp_vlan_tci@16 / tp_vlan_tpid@18`；VLAN 帧 `sockaddr_ll.sll_protocol` 用外层 TPID；`recvmsg` 临时缓冲 65536 字节；JNI `convert_byte_array` 返回 `Vec<u8>`（jni 0.21）；Rust 不新增 libc crate（仅 `jni`）；容器 `mvn-build` 为 Ubuntu 26.04，已安装 rustc/cargo/gcc 1.93.1/15.2 用于构建 `.so`
- 最近一次大任务结论：2026-12-21 新建 `utils-support-native-link` 并在 `192.168.200.200` 的 `mvn-build` 容器完成 Linux `cargo build --release`，产物 `librust_link.so`（291280B）入库；容器内 root/CAP_NET_RAW 回环探针全部通过（自定义 EtherType、802.1Q VLAN 还原、便捷发送、超时、混杂模式、关闭拒绝），JNI 从 jar 内 `native/linux-x86_64/librust_link.so` 正常加载；可复跑探针：`src/test/java/com/chua/link/support/LinuxLinkLoopbackProbe.java`；新增 `.github/workflows/native-link.yml`（linux-x86_64 原生 + linux-aarch64 交叉编译、JNI 导出/架构校验、root 回环冒烟、回填 `build/link-native-artifacts`），aarch64 `cargo check` 通过、CI 用 JNI smoke 类在容器内 `LINK_JNI_SMOKE_OK`
