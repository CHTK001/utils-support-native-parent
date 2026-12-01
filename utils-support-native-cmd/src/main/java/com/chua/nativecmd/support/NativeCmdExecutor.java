package com.chua.nativecmd.support;

import com.chua.common.support.lang.cmd.CmdCallback;
import com.chua.common.support.lang.cmd.CmdExecutors;
import com.chua.common.support.lang.cmd.CmdExecutor;
import com.chua.common.support.lang.cmd.CmdOptions;
import com.chua.common.support.lang.cmd.CmdOutputLine;
import com.chua.common.support.lang.cmd.CmdResult;
import com.chua.common.support.lang.cmd.CmdSession;
import com.chua.common.support.lang.cmd.CmdSessions;
import com.chua.common.support.lang.cmd.LineCallback;
import com.chua.common.support.spi.annotations.Spi;

import java.io.File;
import java.nio.charset.StandardCharsets;
import java.util.Map;
import java.util.StringJoiner;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

/**
 * {@link CmdExecutor} 的 native 实现（SPI 名 {@code native}）。
 *
 * <p>默认执行器仍是 {@code process}；需要时通过
 * {@code CmdExecutors.setDefaultName("native")} 显式启用，或直接使用
 * {@link CmdExecutors} 的 SPI 名称查找。引入本模块即获得 native 会话能力，
 * 平台动态库由 {@code utils-support-native-cmd} 的 GitHub 交叉编译工作流产出。</p>
 *
 * <p>native 库不可用时：{@link #supportsSession()} 返回 {@code false}，
 * {@link #open} 抛出带加载原因的 {@link UnsupportedOperationException}，
 * 不会把链接错误伪装成执行失败。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Spi("native")
public final class NativeCmdExecutor implements CmdExecutor {

    /**
     * 执行器 SPI 名称。
     */
    private static final String NAME = "native";

    /**
     * 同步执行保留的全量输出上限。
     */
    private static final int EXECUTE_HEAD_LINES = Integer.MAX_VALUE;

    /**
     * 空行回调。
     */
    private static final LineCallback EMPTY_LINE_CALLBACK = new LineCallback() {
    };

    /**
     * 空结果回调。
     */
    private static final CmdCallback EMPTY_CALLBACK = new CmdCallback() {
        @Override
        public void onComplete(CmdResult result) {
            // 空回调
        }
    };

    /**
     * 是否已关闭。
     */
    private volatile boolean closed;

    @Override
    public String getName() {
        return NAME;
    }

    @Override
    public boolean supportsSession() {
        return !closed && NativeCmdLibrary.available();
    }

    @Override
    public boolean supportsTreeTermination() {
        return supportsSession();
    }

    @Override
    public CmdSession open(String[] command, CmdOptions options) {
        return open(command, options, null);
    }

    @Override
    public CmdSession open(String[] command, CmdOptions options, Consumer<CmdOutputLine> listener) {
        CmdOptions resolved = resolve(options);
        if (command == null || command.length == 0 || command[0] == null || command[0].isEmpty()) {
            return NativeCmdSession.failed(join(command), resolved,
                    new IllegalArgumentException("Command must not be null or empty"));
        }
        ensureAvailable();
        return launch(command, join(command), resolved, listener);
    }

    @Override
    public CmdSession open(String command, CmdOptions options) {
        return open(command, options, null);
    }

    @Override
    public CmdSession open(String command, CmdOptions options, Consumer<CmdOutputLine> listener) {
        CmdOptions resolved = resolve(options);
        if (command == null || command.isEmpty()) {
            return NativeCmdSession.failed(command, resolved,
                    new IllegalArgumentException("Command must not be null or empty"));
        }
        ensureAvailable();
        return launch(CmdExecutors.parseCommand(command), command, resolved, listener);
    }

    @Override
    public CmdResult execute(String command) {
        if (command == null || command.isEmpty()) {
            return errorResult(command, System.currentTimeMillis(),
                    new IllegalArgumentException("Command must not be null or empty"));
        }
        return await(open(command, executeOptions()), command);
    }

    @Override
    public CmdResult execute(String command, long timeout, TimeUnit unit) {
        if (command == null || command.isEmpty()) {
            return errorResult(command, System.currentTimeMillis(),
                    new IllegalArgumentException("Command must not be null or empty"));
        }
        return await(open(command, executeOptions(timeout, unit)), command);
    }

    @Override
    public CmdResult execute(String[] command) {
        return execute(command, 0L, null);
    }

    @Override
    public CmdResult execute(String[] command, long timeout, TimeUnit unit) {
        if (command == null || command.length == 0) {
            return errorResult(join(command), System.currentTimeMillis(),
                    new IllegalArgumentException("Command must not be null or empty"));
        }
        return await(open(command, executeOptions(timeout, unit)), join(command));
    }

    @Override
    public CmdResult execute(String[] command, long timeout, TimeUnit unit,
                             File workingDirectory, Map<String, String> environment, String input) {
        if (command == null || command.length == 0) {
            return errorResult(join(command), System.currentTimeMillis(),
                    new IllegalArgumentException("Command must not be null or empty"));
        }
        CmdOptions options = options(timeout, unit, workingDirectory, environment, input);
        return await(launch(command, join(command), options, null), join(command));
    }

    @Override
    public CmdResult executeWithOutput(String command, LineCallback callback) {
        return executeWithOutput(command, 0L, null, callback);
    }

    @Override
    public CmdResult executeWithOutput(String command, long timeout, TimeUnit unit, LineCallback callback) {
        LineCallback target = callback == null ? EMPTY_LINE_CALLBACK : callback;
        if (command == null || command.isEmpty()) {
            CmdResult result = errorResult(command, System.currentTimeMillis(),
                    new IllegalArgumentException("Command must not be null or empty"));
            target.onError(command, result.getThrowable());
            return result;
        }
        return executeWithOutput(CmdExecutors.parseCommand(command), command,
                executeOptions(timeout, unit), target);
    }

    @Override
    public CmdResult executeWithOutput(String[] command, LineCallback callback) {
        return executeWithOutput(command, 0L, null, callback);
    }

    @Override
    public CmdResult executeWithOutput(String[] command, long timeout, TimeUnit unit, LineCallback callback) {
        LineCallback target = callback == null ? EMPTY_LINE_CALLBACK : callback;
        if (command == null || command.length == 0) {
            CmdResult result = errorResult(join(command), System.currentTimeMillis(),
                    new IllegalArgumentException("Command must not be null or empty"));
            target.onError(join(command), result.getThrowable());
            return result;
        }
        return executeWithOutput(command, join(command), executeOptions(timeout, unit), target);
    }

    @Override
    public CmdResult executeWithOutput(String[] command, long timeout, TimeUnit unit, LineCallback callback,
                                       File workingDirectory, Map<String, String> environment, String input) {
        LineCallback target = callback == null ? EMPTY_LINE_CALLBACK : callback;
        if (command == null || command.length == 0) {
            CmdResult result = errorResult(join(command), System.currentTimeMillis(),
                    new IllegalArgumentException("Command must not be null or empty"));
            target.onError(join(command), result.getThrowable());
            return result;
        }
        return executeWithOutput(command, join(command),
                options(timeout, unit, workingDirectory, environment, input), target);
    }

    @Override
    public void executeAsync(String command, CmdCallback callback) {
        executeAsync(command, 0L, null, callback);
    }

    @Override
    public void executeAsync(String command, long timeout, TimeUnit unit, CmdCallback callback) {
        CmdCallback target = callback == null ? EMPTY_CALLBACK : callback;
        Thread.ofVirtual().name("cmd-native-async").start(() -> {
            try {
                target.onStart(command);
                CmdResult result = execute(command, timeout, unit);
                if (result.isTimeout()) {
                    target.onTimeout(command, timeout, unit);
                }
                target.onComplete(result);
            } catch (Throwable error) {
                target.onError(command, error);
            }
        });
    }

    @Override
    public void executeAsync(String[] command, CmdCallback callback) {
        executeAsync(command, 0L, null, callback);
    }

    @Override
    public void executeAsync(String[] command, long timeout, TimeUnit unit, CmdCallback callback) {
        CmdCallback target = callback == null ? EMPTY_CALLBACK : callback;
        Thread.ofVirtual().name("cmd-native-async").start(() -> {
            try {
                target.onStart(join(command));
                CmdResult result = execute(command, timeout, unit);
                if (result.isTimeout()) {
                    target.onTimeout(join(command), timeout, unit);
                }
                target.onComplete(result);
            } catch (Throwable error) {
                target.onError(join(command), error);
            }
        });
    }

    @Override
    public void executeAsync(String[] command, long timeout, TimeUnit unit, CmdCallback callback,
                             File workingDirectory, Map<String, String> environment, String input) {
        CmdCallback target = callback == null ? EMPTY_CALLBACK : callback;
        Thread.ofVirtual().name("cmd-native-async").start(() -> {
            try {
                target.onStart(join(command));
                CmdResult result = execute(command, timeout, unit, workingDirectory, environment, input);
                if (result.isTimeout()) {
                    target.onTimeout(join(command), timeout, unit);
                }
                target.onComplete(result);
            } catch (Throwable error) {
                target.onError(join(command), error);
            }
        });
    }

    @Override
    public void close() {
        closed = true;
        NativeCmdLibrary.shutdown();
    }

    /**
     * 启动一个 native 会话。
     *
     * @param command       参数数组
     * @param display       展示用命令
     * @param options       启动参数
     * @param listener      启动前监听器，可为 {@code null}
     * @return 会话
     */
    private CmdSession launch(String[] command, String display, CmdOptions options,
                              Consumer<CmdOutputLine> listener) {
        byte[] stdin = options.stdin() == null ? null : options.stdin().getBytes(options.charset());
        long handle;
        try {
            handle = NativeCmdLibrary.open(command[0], arguments(command), workingDirectory(options),
                    environment(options.environment()), options.inheritEnvironment(), stdin,
                    options.timeoutMillis());
        } catch (RuntimeException error) {
            return NativeCmdSession.failed(display, options, error);
        }
        if (handle <= 0) {
            return NativeCmdSession.failed(display, options,
                    new IllegalStateException("native open failed: " + NativeCmdLibrary.lastError()));
        }
        NativeCmdSession session = new NativeCmdSession(handle, display, options);
        if (listener != null) {
            session.onOutput(listener);
        }
        session.start();
        return CmdSessions.instance().register(session);
    }

    /**
     * 执行带行回调的 native 会话。
     *
     * @param command 参数数组
     * @param display 展示用命令
     * @param options 启动参数
     * @param target  行回调
     * @return 执行结果
     */
    private CmdResult executeWithOutput(String[] command, String display, CmdOptions options,
                                        LineCallback target) {
        try {
            CmdSession session = launch(command, display, options, line -> target.onLine(line.text()));
            CmdResult result = await(session, display);
            target.onComplete(result.getExitCode());
            return result;
        } catch (RuntimeException error) {
            target.onError(display, error);
            return errorResult(display, System.currentTimeMillis(), error);
        }
    }

    /**
     * 等待会话终态；中断时关闭会话并返回错误结果。
     *
     * @param session 会话
     * @param command 展示用命令
     * @return 执行结果
     */
    private static CmdResult await(CmdSession session, String command) {
        try {
            return session.await();
        } catch (InterruptedException error) {
            Thread.currentThread().interrupt();
            session.close();
            return errorResult(command, session.startTimeMillis(), error);
        }
    }

    /**
     * 构建执行参数。
     *
     * @return 参数
     */
    private static CmdOptions executeOptions() {
        return CmdOptions.none().withOutputLimits(EXECUTE_HEAD_LINES, CmdOptions.DEFAULT_TAIL_LINES);
    }

    /**
     * 构建带超时的执行参数。
     *
     * @param timeout 超时值
     * @param unit    超时单位
     * @return 参数
     */
    private static CmdOptions executeOptions(long timeout, TimeUnit unit) {
        CmdOptions base = timeout > 0 && unit != null ? CmdOptions.timeout(timeout, unit) : CmdOptions.none();
        return base.withOutputLimits(EXECUTE_HEAD_LINES, CmdOptions.DEFAULT_TAIL_LINES);
    }

    /**
     * 构建扩展执行参数。
     *
     * @param timeout          超时值
     * @param unit             超时单位
     * @param workingDirectory 工作目录
     * @param environment      附加环境变量
     * @param input            标准输入
     * @return 参数
     */
    private static CmdOptions options(long timeout, TimeUnit unit, File workingDirectory,
                                      Map<String, String> environment, String input) {
        return executeOptions(timeout, unit)
                .withWorkingDirectory(workingDirectory)
                .withEnvironment(environment)
                .withStdin(input);
    }

    /**
     * 补齐默认参数。
     *
     * @param options 调用方参数
     * @return 非空参数
     */
    private static CmdOptions resolve(CmdOptions options) {
        return options == null ? CmdOptions.none() : options;
    }

    /**
     * 参数数组转为 NUL 分隔的 UTF-8 字节。
     *
     * @param command 参数数组
     * @return 参数字节；无参数时为空数组
     */
    private static byte[] arguments(String[] command) {
        if (command.length <= 1) {
            return new byte[0];
        }
        StringJoiner joiner = new StringJoiner("\0");
        for (int index = 1; index < command.length; index++) {
            joiner.add(command[index] == null ? "" : command[index]);
        }
        return joiner.toString().getBytes(StandardCharsets.UTF_8);
    }

    /**
     * 环境变量转为 NUL 分隔的 {@code NAME=VALUE} 字节。
     *
     * @param environment 环境变量
     * @return 环境变量字节；空表时为空数组
     */
    private static byte[] environment(Map<String, String> environment) {
        if (environment == null || environment.isEmpty()) {
            return new byte[0];
        }
        StringJoiner joiner = new StringJoiner("\0");
        environment.forEach((name, value) -> joiner.add(name + "=" + (value == null ? "" : value)));
        return joiner.toString().getBytes(StandardCharsets.UTF_8);
    }

    /**
     * 工作目录绝对路径。
     *
     * @param options 参数
     * @return 绝对路径；未指定返回 {@code null}
     */
    private static String workingDirectory(CmdOptions options) {
        return options.workingDirectory() == null ? null : options.workingDirectory().getAbsolutePath();
    }

    /**
     * 拼接展示命令。
     *
     * @param command 参数数组
     * @return 展示命令
     */
    private static String join(String[] command) {
        if (command == null || command.length == 0) {
            return "";
        }
        StringJoiner joiner = new StringJoiner(" ");
        for (String argument : command) {
            if (argument != null) {
                joiner.add(argument);
            }
        }
        return joiner.toString();
    }

    /**
     * 构建失败结果。
     *
     * @param command   命令
     * @param startTime 起始时间
     * @param error     异常
     * @return 失败结果
     */
    private static CmdResult errorResult(String command, long startTime, Throwable error) {
        return CmdResult.builder()
                .exitCode(CmdResult.EXIT_CODE_ERROR)
                .command(command)
                .startTime(startTime)
                .endTime(System.currentTimeMillis())
                .throwable(error)
                .build();
    }

    /**
     * 确认 native 库可用。
     */
    private void ensureAvailable() {
        if (closed) {
            throw new IllegalStateException("native CmdExecutor is closed");
        }
        if (!NativeCmdLibrary.available()) {
            throw new UnsupportedOperationException("native CmdExecutor unavailable: " + NativeCmdLibrary.loadError());
        }
    }
}
