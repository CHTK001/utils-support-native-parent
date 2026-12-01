package com.chua.nativecmd.support;

import com.chua.common.support.lang.cmd.CmdOptions;
import com.chua.common.support.lang.cmd.CmdOutput;
import com.chua.common.support.lang.cmd.CmdOutputLine;
import com.chua.common.support.lang.cmd.CmdResult;
import com.chua.common.support.lang.cmd.CmdSession;
import com.chua.common.support.lang.cmd.CmdSessionState;

import java.io.ByteArrayOutputStream;
import java.lang.foreign.Arena;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.ValueLayout;
import java.util.Objects;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

/**
 * {@link CmdSession} 的 native 实现。
 *
 * <p>进程创建、双管道读取、整树终止与直接子进程退出由 Rust 库负责；本类负责
 * 字节流解码、逐行切分、有界回放与状态机。契约与 {@code ProcessCmdSession}
 * 保持一致：</p>
 * <ul>
 *     <li>{@link #completion()} 只等直接子进程；</li>
 *     <li>{@link #close(boolean)} 同步返回，返回时直接子进程已退出；</li>
 *     <li>超时由原生侧计时并终止整树，最终状态为 {@link CmdSessionState#TIMED_OUT}；</li>
 *     <li>输出以监听器推送为主，回放有界。</li>
 * </ul>
 *
 * @author CH
 * @since 4.0.0.51
 */
final class NativeCmdSession implements CmdSession {

    /**
     * 单次管道读取缓冲区大小。
     */
    private static final int READ_BUFFER_SIZE = 8192;

    /**
     * 等待管道排空的上限。
     */
    private static final long DRAIN_WAIT_MILLIS = 2000L;

    /**
     * close 等待等待线程完成终态的上限。
     */
    private static final long CLOSE_WAIT_MILLIS = 5000L;

    /**
     * 会话标识。
     */
    private final String id = UUID.randomUUID().toString();

    /**
     * 原生会话句柄；失败会话为 0。
     */
    private final long handle;

    /**
     * 展示用命令字符串。
     */
    private final String displayCommand;

    /**
     * 启动参数。
     */
    private final CmdOptions options;

    /**
     * 标准输出回放。
     */
    private final CmdOutput stdout;

    /**
     * 标准错误回放。
     */
    private final CmdOutput stderr;

    /**
     * 全局输出序号。
     */
    private final java.util.concurrent.atomic.AtomicLong sequence = new java.util.concurrent.atomic.AtomicLong();

    /**
     * 实时监听器。
     */
    private final CopyOnWriteArrayList<Consumer<CmdOutputLine>> listeners = new CopyOnWriteArrayList<>();

    /**
     * 终态闩锁。
     */
    private final CountDownLatch terminal = new CountDownLatch(1);

    /**
     * 两路读取线程结束闩锁。
     */
    private final CountDownLatch drained;

    /**
     * 完成 future。
     */
    private final CompletableFuture<CmdResult> completion = new CompletableFuture<>();

    /**
     * 状态开关锁。
     */
    private final Object lifecycleLock = new Object();

    /**
     * close 幂等锁。
     */
    private final Object closeLock = new Object();

    /**
     * 启动时间。
     */
    private final long startTimeMillis;

    /**
     * 直接子进程号。
     */
    private final long pid;

    /**
     * 会话状态。
     */
    private volatile CmdSessionState state;

    /**
     * 退出码。
     */
    private volatile Integer exitCode;

    /**
     * 结束时间。
     */
    private volatile long endTimeMillis;

    /**
     * 是否超时。
     */
    private volatile boolean timedOut;

    /**
     * 执行异常。
     */
    private volatile Throwable failure;

    /**
     * 是否已释放原生会话。
     */
    private volatile boolean closed;

    NativeCmdSession(long handle, String displayCommand, CmdOptions options) {
        this.handle = handle;
        this.displayCommand = displayCommand;
        this.options = options;
        this.stdout = new CmdOutput(options.headLines(), options.tailLines());
        this.stderr = new CmdOutput(options.headLines(), options.tailLines());
        this.startTimeMillis = System.currentTimeMillis();
        this.drained = new CountDownLatch(handle == 0 ? 0 : 2);
        this.pid = handle == 0 ? -1L : NativeCmdLibrary.pid(handle);
        this.state = handle == 0 ? CmdSessionState.CLOSED : CmdSessionState.RUNNING;
        if (handle == 0) {
            this.exitCode = CmdResult.EXIT_CODE_ERROR;
            this.endTimeMillis = this.startTimeMillis;
        }
    }

    /**
     * 创建启动失败即终态的会话。
     *
     * @param displayCommand 展示用命令
     * @param options        启动参数
     * @param error          失败原因
     * @return 终态会话
     */
    static NativeCmdSession failed(String displayCommand, CmdOptions options, Throwable error) {
        NativeCmdSession session = new NativeCmdSession(0L, displayCommand, options);
        session.failure = error;
        session.terminal.countDown();
        session.completion.complete(session.buildResult());
        return session;
    }

    /**
     * 启动读取线程与等待线程。
     */
    void start() {
        if (handle == 0) {
            return;
        }
        Thread out = new Thread(() -> readLoop(false), "cmd-native-stdout-" + shortId());
        Thread err = new Thread(() -> readLoop(true), "cmd-native-stderr-" + shortId());
        Thread waiter = new Thread(this::waitLoop, "cmd-native-wait-" + shortId());
        out.setDaemon(true);
        err.setDaemon(true);
        waiter.setDaemon(true);
        out.start();
        err.start();
        waiter.start();
    }

    /**
     * 一路管道读取循环。
     *
     * @param stderr 是否为标准错误
     */
    private void readLoop(boolean stderr) {
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment buffer = arena.allocate(READ_BUFFER_SIZE);
            ByteArrayOutputStream line = new ByteArrayOutputStream();
            while (true) {
                int read;
                try {
                    read = NativeCmdLibrary.read(handle, stderr, buffer, READ_BUFFER_SIZE);
                } catch (RuntimeException error) {
                    failure = error;
                    break;
                }
                if (read <= 0) {
                    break;
                }
                byte[] chunk = buffer.asSlice(0, read).toArray(ValueLayout.JAVA_BYTE);
                for (byte value : chunk) {
                    if (value == '\n') {
                        emitLine(line.toByteArray(), stderr);
                        line.reset();
                    } else {
                        line.write(value);
                    }
                }
            }
            if (line.size() > 0) {
                emitLine(line.toByteArray(), stderr);
            }
        } catch (RuntimeException error) {
            failure = error;
        } finally {
            drained.countDown();
        }
    }

    /**
     * 解码一行并处理回车/退格。
     *
     * @param bytes  行字节
     * @param stderr 是否为标准错误
     */
    private void emitLine(byte[] bytes, boolean stderr) {
        String decoded = new String(bytes, options.charset());
        StringBuilder buffer = new StringBuilder();
        int cursor = 0;
        for (int index = 0; index < decoded.length(); index++) {
            char value = decoded.charAt(index);
            if (value == '\r') {
                cursor = 0;
            } else if (value == '\b') {
                if (cursor > 0) {
                    cursor--;
                }
            } else {
                if (cursor < buffer.length()) {
                    buffer.setCharAt(cursor, value);
                } else {
                    buffer.append(value);
                }
                cursor++;
            }
        }
        emit(stderr, buffer.toString());
    }

    /**
     * 推送一行并写入回放。
     *
     * @param stderr 是否为标准错误
     * @param text   行内容
     */
    private void emit(boolean stderr, String text) {
        long seq = sequence.incrementAndGet();
        (stderr ? this.stderr : this.stdout).append(text);
        if (listeners.isEmpty()) {
            return;
        }
        CmdOutputLine line = new CmdOutputLine(seq, stderr, text);
        for (Consumer<CmdOutputLine> listener : listeners) {
            try {
                listener.accept(line);
            } catch (RuntimeException ignored) {
                // 监听器异常不能打断管道读取
            }
        }
    }

    /**
     * 等待直接子进程退出。
     */
    private void waitLoop() {
        try {
            NativeCmdLibrary.wait(handle, -1L);
            int code = NativeCmdLibrary.exitCode(handle);
            boolean timeout = NativeCmdLibrary.timedOut(handle);
            finishTerminal(code, timeout);
        } catch (RuntimeException error) {
            failure = error;
            finishTerminal(CmdResult.EXIT_CODE_ERROR, false);
        }
    }

    /**
     * 进入终态并完成 future。
     *
     * @param code    原生退出码
     * @param timeout 是否超时
     */
    private void finishTerminal(int code, boolean timeout) {
        CmdResult result;
        synchronized (lifecycleLock) {
            if (terminal.getCount() == 0) {
                return;
            }
            this.timedOut = timeout;
            if (timeout) {
                this.exitCode = CmdResult.EXIT_CODE_TIMEOUT;
            } else if (code < 0 && failure != null) {
                this.exitCode = CmdResult.EXIT_CODE_ERROR;
            } else {
                this.exitCode = code;
            }
            this.endTimeMillis = System.currentTimeMillis();
            this.state = timeout ? CmdSessionState.TIMED_OUT : CmdSessionState.CLOSED;
            result = buildResult();
            terminal.countDown();
        }
        completion.complete(result);
    }

    /**
     * 构建结果快照。
     *
     * @return 结果
     */
    private CmdResult buildResult() {
        int code = exitCode == null ? CmdResult.EXIT_CODE_ERROR : exitCode;
        return CmdResult.builder()
                .exitCode(code)
                .stdout(stdout.text())
                .stderr(stderr.text())
                .command(displayCommand)
                .startTime(startTimeMillis)
                .endTime(endTimeMillis)
                .timeout(timedOut)
                .throwable(failure)
                .build();
    }

    /**
     * 等待两路读取线程结束，超时放弃。
     */
    private void awaitDrain() {
        if (handle == 0) {
            return;
        }
        try {
            drained.await(DRAIN_WAIT_MILLIS, TimeUnit.MILLISECONDS);
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
        }
    }

    /**
     * 会话标识短写。
     *
     * @return 短标识
     */
    private String shortId() {
        return id.substring(0, 8);
    }

    @Override
    public String id() {
        return id;
    }

    @Override
    public String command() {
        return displayCommand;
    }

    @Override
    public long pid() {
        return pid;
    }

    @Override
    public CmdSessionState state() {
        return state;
    }

    @Override
    public boolean isAlive() {
        return !state.isTerminal();
    }

    @Override
    public boolean treeAlive() {
        if (handle == 0 || closed) {
            return false;
        }
        return NativeCmdLibrary.treeAlive(handle);
    }

    @Override
    public Integer exitCode() {
        return exitCode;
    }

    @Override
    public long startTimeMillis() {
        return startTimeMillis;
    }

    @Override
    public long endTimeMillis() {
        return endTimeMillis;
    }

    @Override
    public CmdOutput stdout() {
        return stdout;
    }

    @Override
    public CmdOutput stderr() {
        return stderr;
    }

    @Override
    public void onOutput(Consumer<CmdOutputLine> listener) {
        listeners.add(Objects.requireNonNull(listener, "Output listener must not be null"));
    }

    @Override
    public CompletableFuture<CmdResult> completion() {
        return completion;
    }

    @Override
    public CmdResult await() throws InterruptedException {
        terminal.await();
        awaitDrain();
        return buildResult();
    }

    @Override
    public boolean awaitTermination(long timeout, TimeUnit unit) throws InterruptedException {
        if (terminal.getCount() == 0) {
            return true;
        }
        return terminal.await(timeout, unit == null ? TimeUnit.MILLISECONDS : unit);
    }

    @Override
    public CmdResult toResult() {
        return state.isTerminal() ? buildResult() : null;
    }

    @Override
    public void close() {
        close(true);
    }

    @Override
    public void close(boolean graceful) {
        if (handle == 0) {
            return;
        }
        synchronized (closeLock) {
            if (closed) {
                return;
            }
            try {
                NativeCmdLibrary.close(handle, graceful);
                try {
                    terminal.await(CLOSE_WAIT_MILLIS, TimeUnit.MILLISECONDS);
                } catch (InterruptedException error) {
                    Thread.currentThread().interrupt();
                }
                if (terminal.getCount() > 0) {
                    finishTerminal(NativeCmdLibrary.exitCode(handle), NativeCmdLibrary.timedOut(handle));
                }
                awaitDrain();
                NativeCmdLibrary.dispose(handle);
            } catch (RuntimeException error) {
                failure = error;
                finishTerminal(CmdResult.EXIT_CODE_ERROR, false);
            } finally {
                closed = true;
            }
        }
    }
}
