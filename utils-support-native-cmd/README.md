# utils-support-native-cmd

`com.chua.common.support.lang.cmd.CmdExecutor` 的 native 实现（Rust cdylib + JDK 25 FFM）。

- SPI 名：`native`
- 默认执行器仍是 `process`，需要时 `CmdExecutors.setDefaultName("native")` 或按名查找
- 四平台产物由 GitHub Actions 交叉编译：`native-cmd.yml`

## 能力边界

| 能力 | 实现 |
| --- | --- |
| 启动/等待分离 | `cmd_native_open` + `cmd_native_wait` |
| stdout/stderr 分路 | 两个独立管道，Java 侧解码与逐行切分 |
| 实时推送 | Java `CmdSession.onOutput`（读取线程推送） |
| 有界回放 | Java `CmdOutput`（头/尾保留） |
| 同步关闭 | `cmd_native_close` 杀整树并等待直接子进程 |
| 整树终止 | Windows Job Object；Unix `setsid` + 进程组信号 |
| 超时 | Rust 看门狗线程到点杀树，状态 `TIMED_OUT` |
| 标准输入 | 提交时一次写入并关闭管道；`null` 表示立即 EOF |

## C ABI

| 函数 | 说明 |
| --- | --- |
| `cmd_native_version()` | 版本字符串，调用方 `free` |
| `cmd_native_open(program, args, args_len, cwd, env, env_len, inherit_env, stdin, stdin_len, timeout_ms)` | 返回句柄，0 失败 |
| `cmd_native_read(handle, stderr, buf, cap)` | 阻塞读取；0=EOF，负=错误 |
| `cmd_native_wait(handle, timeout_ms)` | 只等直接子进程；0=退出，1=超时 |
| `cmd_native_close(handle, graceful)` | 杀整树并等待直接子进程 |
| `cmd_native_state/exit_code/pid/tree_alive/timed_out` | 状态查询 |
| `cmd_native_last_error()` | 最近错误，调用方 `free` |
| `cmd_native_dispose(handle)` / `cmd_native_shutdown()` | 释放会话 / 全部会话 |

`args` 与 `env` 是 NUL 分隔的 UTF-8 字节（不是 C 字符串，必须带长度）；`env` 每项为 `NAME=VALUE`。

## 本地构建

```bash
cd src/main/rust
./build.sh windows x86_64 release   # 或 linux/darwin、aarch64
```

产物复制到 `src/main/resources/native/<platform>/`，platform 目录与 `NativeUtils.getPlatformDir()` 一致。

## CI

`.github/workflows/native-cmd.yml`：

- 矩阵：`windows-x86_64`、`linux-x86_64`、`darwin-x86_64`、`darwin-aarch64`
- 构建 → 产物存在性 → 导出符号 → 架构断言 → Python ctypes 真跑一次会话与整树终止
- 回填分支 `build/native-cmd-artifacts`，由维护者合并回 `main`

## 运行要求

- JDK 25，启动参数加 `--enable-native-access=ALL-UNNAMED`
- 动态库必须位于 classpath 的 `native/<platform>/` 下，由 `NativeLoader` 抽取并加载
- Java 侧依赖 `utils-support-common-starter` 的会话契约（`CmdOptions` / `CmdSession` / `CmdSessions`）

## 已知边界

- Windows 的 Job Object 赋值发生在进程创建之后，极短命的孙进程可能先于赋值创建；常规命令不受影响。
- `close(true)` 在 Windows 仍以 `TerminateJobObject` 终止整树，不保证应用层信号处理。
- 原生侧不负责字符集解码与行切分；这两件事由 Java 按 `CmdOptions.charset()` 完成。
