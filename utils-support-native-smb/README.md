# utils-support-native-smb

SMB2/3 能力模块：**Rust 服务端** + **纯 Java 客户端** + **FileStorage SPI**。

> 本模块由原 `utils-support-network-parent/utils-support-smb-starter` 整体并入，该模块已删除。
> 合并原因：SMB 是一个能力族，服务端（Rust）、客户端（smbj）、存储适配（FileStorage SPI）
> 三者必须同版本演进；拆在两个仓里会导致「客户端版本与服务端 native 版本不匹配」难以追溯。
> 现在只需一个坐标 `com.chua:utils-support-native-smb`。

## 三种用法

### 1. SMB 服务端（Rust native）

```java
SmbServer server = SmbServer.builder()
        .host("0.0.0.0")
        .port(445)
        .shareName("smbshare")
        .rootPath("/tmp/smbroot")
        .user("admin")
        .password("secret")
        .build();
server.start();   // 内部经 RustSmbServerBridge 调 Rust cdylib
server.stop();
```

底层实现链：`SmbServer`（生命周期）→ `RustSmbServerBridge`（FFM 绑定）→ `lib` 里的 Rust cdylib
（`smb-server` crate）。**未暴露 SMB3 加密协商**：`doStart()` 会 `rejectStreamEncryption`，
需要加密请走 VPN 或下层隧道。

### 2. SMB 客户端（纯 Java，无 native 依赖）

```java
try (SmbClient client = SmbClient.create("smb://admin:pass@192.168.1.10:445/share")
        .connect().login().openShare().cd("/folder")) {
    client.upload(inputStream, "test.txt");
    client.download("test.txt", outputStream);
    client.listFiles("/");
}
```

`SmbClient implements network.client.Client`，基于 `com.hierynomus:smbj`。
注意 `connect()` 只建传输连接，还需 `login()` 与 `openShare()` 才能收发文件。

### 3. 文件存储 SPI（自动发现）

```java
BucketSetting setting = BucketSetting.builder()
        .endpoint("192.168.1.10")    // 服务器地址，可带 smb:// 与端口
        .bucket("shared")            // share 名称
        .accessKeyId("admin")        // SMB 用户名
        .accessKeySecret("password") // SMB 密码
        .build();

FileStorage storage = FileStorage.createStorage("smb", setting);
```

`SmbFileStorage` 标 `@Spi("smb")`，索引在
`src/main/resources/META-INF/extensions/com.chua.common.support.storage.FileStorage`，
`FileStorage` 门户按名字 `smb` 自动发现，无需手工 new。

## 依赖

| 依赖 | 用途 |
| --- | --- |
| `utils-support-common-starter` | `Client` / `AbstractServer` / `FileStorage` SPI 契约 |
| `com.hierynomus:smbj:0.14.0` | 纯 Java SMB2/3 客户端（服务端不依赖它） |
| `org.projectlombok:lombok` | `provided` |

运行期无需额外下载：Rust cdylib 已按平台预编译在 `src/main/resources/native/<平台>/`。

## 构建说明

四平台产物以 CI（`native-*.yml`）为准，详见仓库级 AGENTS.md。
本地仅验证 Java 侧：

```bash
mvn -o -q -f utils-support-native-smb compile -DskipTests
```

## 被谁使用

调用方见各自 `pom.xml` 的依赖配置。原 `utils-support-smb-starter` 的依赖方请改为本模块坐标
（模块内包名 `com.chua.smb.*` 与 `com.chua.nativesmb.*` 均未变）。
