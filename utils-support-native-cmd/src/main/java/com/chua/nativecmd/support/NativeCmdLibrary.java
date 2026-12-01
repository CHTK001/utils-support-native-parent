package com.chua.nativecmd.support;

import com.chua.common.support.utils.NativeLoader;
import com.chua.common.support.utils.NativeUtils;

import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.foreign.ValueLayout;
import java.lang.invoke.MethodHandle;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;

/**
 * {@code chua_native_cmd} 动态库的 FFM 绑定。
 *
 * <p>只负责“调用原生函数 + 管理返回字符串”，进程/会话状态机全部在
 * {@link NativeCmdSession} 中。库加载失败时 {@link #available()} 返回
 * {@code false}，{@link #loadError()} 给出原因，不把 {@code UnsatisfiedLinkError}
 * 抛给业务调用方。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
public final class NativeCmdLibrary {

    /**
     * 原生库名（去扩展名）。
     */
    private static final String LIBRARY_NAME = "chua_native_cmd";

    /**
     * 读取原生字符串时的最大长度，防止坏指针读出越界。
     */
    private static final int MAX_STRING_BYTES = 1 << 16;

    /**
     * 系统 Linker。
     */
    private static final Linker LINKER = Linker.nativeLinker();

    /**
     * 加载失败的根因；只在 {@link Bindings} 初始化失败时写入。
     */
    private static final class State {
        private static volatile Throwable error;

        private State() {
        }
    }

    /**
     * 原生符号句柄持有者。
     *
     * <p>与其它 native 模块一致，把静态初始化放在独立持有者里：类初始化失败会
     * 被 JVM 标记为不可用，外层 {@link #available()} 必须能捕获这个错误而不是
     * 让 {@code NoClassDefFoundError} 穿透。</p>
     */
    private static final class Bindings {

        private static final MethodHandle OPEN;
        private static final MethodHandle READ;
        private static final MethodHandle WAIT;
        private static final MethodHandle CLOSE;
        private static final MethodHandle STATE;
        private static final MethodHandle EXIT_CODE;
        private static final MethodHandle PID;
        private static final MethodHandle TREE_ALIVE;
        private static final MethodHandle TIMED_OUT;
        private static final MethodHandle LAST_ERROR;
        private static final MethodHandle VERSION;
        private static final MethodHandle FREE;
        private static final MethodHandle DISPOSE;
        private static final MethodHandle SHUTDOWN;
        private static final MethodHandle SESSION_COUNT;

        static {
            try {
                Path target = NativeUtils.tempRoot().resolve("chua-native-cmd");
                NativeLoader.of(LIBRARY_NAME)
                        .toTarget(target)
                        .glob("*" + LIBRARY_NAME + "*")
                        .load();
                SymbolLookup lookup = SymbolLookup.loaderLookup();
                OPEN = LINKER.downcallHandle(find(lookup, "cmd_native_open"), FunctionDescriptor.of(
                        ValueLayout.JAVA_LONG,
                        ValueLayout.ADDRESS, ValueLayout.ADDRESS, ValueLayout.JAVA_LONG,
                        ValueLayout.ADDRESS, ValueLayout.ADDRESS, ValueLayout.JAVA_LONG,
                        ValueLayout.JAVA_INT, ValueLayout.ADDRESS, ValueLayout.JAVA_LONG,
                        ValueLayout.JAVA_LONG));
                READ = LINKER.downcallHandle(find(lookup, "cmd_native_read"), FunctionDescriptor.of(
                        ValueLayout.JAVA_INT, ValueLayout.JAVA_LONG, ValueLayout.JAVA_INT,
                        ValueLayout.ADDRESS, ValueLayout.JAVA_LONG));
                WAIT = LINKER.downcallHandle(find(lookup, "cmd_native_wait"), FunctionDescriptor.of(
                        ValueLayout.JAVA_INT, ValueLayout.JAVA_LONG, ValueLayout.JAVA_LONG));
                CLOSE = LINKER.downcallHandle(find(lookup, "cmd_native_close"), FunctionDescriptor.of(
                        ValueLayout.JAVA_INT, ValueLayout.JAVA_LONG, ValueLayout.JAVA_INT));
                STATE = LINKER.downcallHandle(find(lookup, "cmd_native_state"), FunctionDescriptor.of(
                        ValueLayout.JAVA_INT, ValueLayout.JAVA_LONG));
                EXIT_CODE = LINKER.downcallHandle(find(lookup, "cmd_native_exit_code"), FunctionDescriptor.of(
                        ValueLayout.JAVA_INT, ValueLayout.JAVA_LONG));
                PID = LINKER.downcallHandle(find(lookup, "cmd_native_pid"), FunctionDescriptor.of(
                        ValueLayout.JAVA_LONG, ValueLayout.JAVA_LONG));
                TREE_ALIVE = LINKER.downcallHandle(find(lookup, "cmd_native_tree_alive"), FunctionDescriptor.of(
                        ValueLayout.JAVA_INT, ValueLayout.JAVA_LONG));
                TIMED_OUT = LINKER.downcallHandle(find(lookup, "cmd_native_timed_out"), FunctionDescriptor.of(
                        ValueLayout.JAVA_INT, ValueLayout.JAVA_LONG));
                LAST_ERROR = LINKER.downcallHandle(find(lookup, "cmd_native_last_error"), FunctionDescriptor.of(
                        ValueLayout.ADDRESS));
                VERSION = LINKER.downcallHandle(find(lookup, "cmd_native_version"), FunctionDescriptor.of(
                        ValueLayout.ADDRESS));
                FREE = LINKER.downcallHandle(find(lookup, "cmd_native_free_string"), FunctionDescriptor.ofVoid(
                        ValueLayout.ADDRESS));
                DISPOSE = LINKER.downcallHandle(find(lookup, "cmd_native_dispose"), FunctionDescriptor.ofVoid(
                        ValueLayout.JAVA_LONG));
                SHUTDOWN = LINKER.downcallHandle(find(lookup, "cmd_native_shutdown"), FunctionDescriptor.ofVoid());
                SESSION_COUNT = LINKER.downcallHandle(find(lookup, "cmd_native_session_count"), FunctionDescriptor.of(
                        ValueLayout.JAVA_INT));
            } catch (Throwable error) {
                State.error = error;
                throw new ExceptionInInitializerError(error);
            }
        }

        private Bindings() {
        }

        /**
         * 触发静态初始化；已经成功时为空操作。
         */
        private static void ensureAvailable() {
        }

        /**
         * 查找符号，缺失时抛出带名字的链接错误。
         *
         * @param lookup 符号查找器
         * @param name   符号名
         * @return 符号地址
         */
        private static MemorySegment find(SymbolLookup lookup, String name) {
            return lookup.find(name).orElseThrow(() -> new UnsatisfiedLinkError("missing native symbol: " + name));
        }
    }

    private NativeCmdLibrary() {
    }

    /**
     * 原生库是否可用。
     *
     * @return 加载成功返回 {@code true}
     */
    public static boolean available() {
        try {
            Bindings.ensureAvailable();
            return true;
        } catch (Throwable error) {
            return false;
        }
    }

    /**
     * 获取加载失败原因。
     *
     * @return 失败原因；可用时返回空串
     */
    public static String loadError() {
        try {
            Bindings.ensureAvailable();
            return "";
        } catch (Throwable error) {
            Throwable cause = State.error;
            return cause == null ? "chua_native_cmd unavailable" : cause.toString();
        }
    }

    /**
     * 获取原生库版本。
     *
     * @return 版本字符串
     */
    public static String version() {
        ensureAvailable();
        try {
            return takeString((MemorySegment) Bindings.VERSION.invokeExact());
        } catch (Throwable error) {
            throw new IllegalStateException("read native version failed", error);
        }
    }

    /**
     * 启动一个原生会话。
     *
     * @param program            程序路径
     * @param args               参数，NUL 分隔的 UTF-8 字节
     * @param workingDirectory   工作目录，可为 {@code null}
     * @param environment        环境变量，NUL 分隔的 {@code NAME=VALUE}
     * @param inheritEnvironment 是否继承父进程环境
     * @param stdin              标准输入内容，可为 {@code null}
     * @param timeoutMillis      超时毫秒数，{@code 0} 表示不超时
     * @return 会话句柄；失败返回 {@code 0}
     */
    public static long open(String program, byte[] args, String workingDirectory, byte[] environment,
                            boolean inheritEnvironment, byte[] stdin, long timeoutMillis) {
        ensureAvailable();
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment programSegment = arena.allocateFrom(program, StandardCharsets.UTF_8);
            MemorySegment argsSegment = bytes(arena, args);
            MemorySegment directorySegment = workingDirectory == null
                    ? MemorySegment.NULL
                    : arena.allocateFrom(workingDirectory, StandardCharsets.UTF_8);
            MemorySegment environmentSegment = bytes(arena, environment);
            MemorySegment stdinSegment = bytes(arena, stdin);
            return (long) Bindings.OPEN.invokeExact(
                    programSegment,
                    argsSegment, (long) length(args),
                    directorySegment,
                    environmentSegment, (long) length(environment),
                    inheritEnvironment ? 1 : 0,
                    stdinSegment, (long) length(stdin),
                    timeoutMillis);
        } catch (Throwable error) {
            throw new IllegalStateException("native cmd open failed", error);
        }
    }

    /**
     * 阻塞读取一路管道。
     *
     * @param handle   会话句柄
     * @param stderr   是否读取标准错误
     * @param buffer   目标缓冲区
     * @param capacity 缓冲区容量
     * @return 读取字节数；{@code 0} 表示 EOF，负数表示错误
     */
    public static int read(long handle, boolean stderr, MemorySegment buffer, int capacity) {
        ensureAvailable();
        try {
            return (int) Bindings.READ.invokeExact(handle, stderr ? 1 : 0, buffer, (long) capacity);
        } catch (Throwable error) {
            throw new IllegalStateException("native cmd read failed", error);
        }
    }

    /**
     * 等待直接子进程退出。
     *
     * @param handle      会话句柄
     * @param timeoutMs   等待毫秒数；负数表示无限等待
     * @return {@code 0} 已退出，{@code 1} 超时返回，负数表示错误
     */
    public static int wait(long handle, long timeoutMs) {
        ensureAvailable();
        try {
            return (int) Bindings.WAIT.invokeExact(handle, timeoutMs);
        } catch (Throwable error) {
            throw new IllegalStateException("native cmd wait failed", error);
        }
    }

    /**
     * 关闭会话并终止整棵进程树。
     *
     * @param handle   会话句柄
     * @param graceful 是否先尝试正常终止
     * @return {@code 0} 成功
     */
    public static int close(long handle, boolean graceful) {
        ensureAvailable();
        try {
            return (int) Bindings.CLOSE.invokeExact(handle, graceful ? 1 : 0);
        } catch (Throwable error) {
            throw new IllegalStateException("native cmd close failed", error);
        }
    }

    /**
     * 查询会话状态。
     *
     * @param handle 会话句柄
     * @return {@code 0} 运行中，{@code 1} 已退出，{@code 2} 已超时，负数未知
     */
    public static int state(long handle) {
        ensureAvailable();
        try {
            return (int) Bindings.STATE.invokeExact(handle);
        } catch (Throwable error) {
            return -1;
        }
    }

    /**
     * 查询退出码。
     *
     * @param handle 会话句柄
     * @return 退出码；未知返回 {@code -1}
     */
    public static int exitCode(long handle) {
        ensureAvailable();
        try {
            return (int) Bindings.EXIT_CODE.invokeExact(handle);
        } catch (Throwable error) {
            return -1;
        }
    }

    /**
     * 查询直接子进程号。
     *
     * @param handle 会话句柄
     * @return 进程号；未知返回 {@code -1}
     */
    public static long pid(long handle) {
        ensureAvailable();
        try {
            return (long) Bindings.PID.invokeExact(handle);
        } catch (Throwable error) {
            return -1L;
        }
    }

    /**
     * 查询进程树是否仍有存活进程。
     *
     * @param handle 会话句柄
     * @return 有存活进程返回 {@code true}
     */
    public static boolean treeAlive(long handle) {
        ensureAvailable();
        try {
            return (int) Bindings.TREE_ALIVE.invokeExact(handle) != 0;
        } catch (Throwable error) {
            return false;
        }
    }

    /**
     * 是否因超时终止。
     *
     * @param handle 会话句柄
     * @return 超时返回 {@code true}
     */
    public static boolean timedOut(long handle) {
        ensureAvailable();
        try {
            return (int) Bindings.TIMED_OUT.invokeExact(handle) != 0;
        } catch (Throwable error) {
            return false;
        }
    }

    /**
     * 获取最近一次错误。
     *
     * @return 错误文本；没有错误时可能为空串
     */
    public static String lastError() {
        if (!available()) {
            return loadError();
        }
        try {
            return takeString((MemorySegment) Bindings.LAST_ERROR.invokeExact());
        } catch (Throwable error) {
            return "read native error failed: " + error;
        }
    }

    /**
     * 释放原生会话。
     *
     * @param handle 会话句柄
     */
    public static void dispose(long handle) {
        if (!available() || handle <= 0) {
            return;
        }
        try {
            Bindings.DISPOSE.invokeExact(handle);
        } catch (Throwable ignored) {
            // 释放失败不影响 Java 侧终态
        }
    }

    /**
     * 终止全部原生会话。
     */
    public static void shutdown() {
        if (!available()) {
            return;
        }
        try {
            Bindings.SHUTDOWN.invokeExact();
        } catch (Throwable ignored) {
            // 关闭链路上的失败不允许把异常抛给调用方
        }
    }

    /**
     * 当前原生会话数量。
     *
     * @return 会话数量
     */
    public static int sessionCount() {
        if (!available()) {
            return 0;
        }
        try {
            return (int) Bindings.SESSION_COUNT.invokeExact();
        } catch (Throwable error) {
            return 0;
        }
    }

    /**
     * 确认原生库可用，不可用时抛出带原因的异常。
     */
    private static void ensureAvailable() {
        try {
            Bindings.ensureAvailable();
        } catch (Throwable error) {
            throw new UnsupportedOperationException("chua_native_cmd 不可用: " + loadError(), error);
        }
    }

    /**
     * 把字节数组复制到临时原生内存；空数组返回 NULL。
     *
     * @param arena 生命周期
     * @param data  字节数组
     * @return 原生内存段
     */
    private static MemorySegment bytes(Arena arena, byte[] data) {
        if (data == null || data.length == 0) {
            return MemorySegment.NULL;
        }
        MemorySegment segment = arena.allocate(data.length);
        MemorySegment.copy(data, 0, segment, ValueLayout.JAVA_BYTE, 0, data.length);
        return segment;
    }

    /**
     * 数组长度，空数组按 0 处理。
     *
     * @param data 字节数组
     * @return 长度
     */
    private static int length(byte[] data) {
        return data == null ? 0 : data.length;
    }

    /**
     * 读取并释放原生字符串。
     *
     * @param pointer 原生字符串指针
     * @return 字符串；空指针返回 {@code null}
     * @throws Throwable FFM 调用失败
     */
    private static String takeString(MemorySegment pointer) throws Throwable {
        if (pointer == null || pointer.equals(MemorySegment.NULL)) {
            return null;
        }
        try {
            return pointer.reinterpret(MAX_STRING_BYTES).getString(0, StandardCharsets.UTF_8);
        } finally {
            Bindings.FREE.invokeExact(pointer);
        }
    }
}
