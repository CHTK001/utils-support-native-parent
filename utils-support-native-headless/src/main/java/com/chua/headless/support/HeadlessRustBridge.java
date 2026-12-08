package com.chua.headless.support;

import com.chua.common.support.lang.json.Json;
import com.chua.common.support.utils.NativeLoader;
import com.chua.common.support.utils.NativeUtils;
import lombok.extern.slf4j.Slf4j;

import java.lang.foreign.Arena;
import java.lang.foreign.FunctionDescriptor;
import java.lang.foreign.Linker;
import java.lang.foreign.MemorySegment;
import java.lang.foreign.SymbolLookup;
import java.lang.foreign.ValueLayout;
import java.lang.invoke.MethodHandle;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicReference;

/**
 * Rust 无头浏览器原生库的 Java FFM 门面
 *
 * <p>加载 {@code headless_rust.dll/.so/.dylib}，通过 JDK FFM（{@code java.lang.foreign}）
 * 调用三个稳定符号：</p>
 * <ul>
 *   <li>{@code pw_call(requestJson)} —— 传入动作信封，返回响应 JSON；</li>
 *   <li>{@code pw_free_string(ptr)} —— 释放上一条响应；</li>
 *   <li>{@code pw_version()} —— 返回静态版本串，无需释放。</li>
 * </ul>
 *
 * <p>请求信封：{@code {"action":"gotoPage","handle":1,"params":{...}}}；
 * 响应信封：{@code {"ok":...}} 或 {@code {"error":"..."}}。</p>
 *
 * <p>原生库缺失或加载失败时不抛异常，{@link #isLoaded()} 返回 false；
 * 调用方应在使用前检查并给出可读降级。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Slf4j
public final class HeadlessRustBridge {

    /**
     * 原生库逻辑名（与 resources/native 目录中的文件名一致）
     */
    private static final String LIBRARY_NAME = "headless_rust";

    /**
     * 是否已成功加载
     */
    private static final AtomicBoolean LOADED = new AtomicBoolean(false);

    /**
     * 加载失败原因
     */
    private static final AtomicReference<Throwable> LOAD_ERROR = new AtomicReference<>();

    /**
     * 原生链接器
     */
    private static final Linker LINKER = Linker.nativeLinker();

    /**
     * pw_call 句柄
     */
    private static MethodHandle callHandle;

    /**
     * pw_free_string 句柄
     */
    private static MethodHandle freeHandle;

    /**
     * pw_version 句柄
     */
    private static MethodHandle versionHandle;

    static {
        load();
    }

    /**
     * 私有构造器，禁止实例化
     */
    private HeadlessRustBridge() {
    }

    /**
     * 加载原生库并解析符号
     */
    private static void load() {
        try {
            NativeLoader.of("headless-rust")
                    .toTarget(NativeUtils.tempRoot().resolve("headless-rust"))
                    .glob("*" + LIBRARY_NAME + "*")
                    .load();
            Path library = NativeUtils.tempRoot().resolve("headless-rust")
                    .resolve(System.mapLibraryName(LIBRARY_NAME));
            SymbolLookup lookup = SymbolLookup.libraryLookup(library, Arena.ofAuto());
            callHandle = LINKER.downcallHandle(
                    lookup.find("pw_call").orElseThrow(() -> new IllegalStateException("未找到 pw_call")),
                    FunctionDescriptor.of(ValueLayout.ADDRESS, ValueLayout.ADDRESS));
            freeHandle = LINKER.downcallHandle(
                    lookup.find("pw_free_string").orElseThrow(() -> new IllegalStateException("未找到 pw_free_string")),
                    FunctionDescriptor.ofVoid(ValueLayout.ADDRESS));
            versionHandle = LINKER.downcallHandle(
                    lookup.find("pw_version").orElseThrow(() -> new IllegalStateException("未找到 pw_version")),
                    FunctionDescriptor.of(ValueLayout.ADDRESS));
            LOADED.set(true);
            log.info("[headless] 原生库加载成功: {}", version());
        } catch (Throwable e) {
            LOAD_ERROR.set(e);
            LOADED.set(false);
            log.warn("[headless] 原生库加载失败: {}", e.getMessage());
        }
    }

    /**
     * 原生库是否已加载
     *
     * @return true 表示可用
     */
    public static boolean isLoaded() {
        return LOADED.get();
    }

    /**
     * 加载失败原因
     *
     * @return 异常，未失败时为 null
     */
    public static Throwable loadError() {
        return LOAD_ERROR.get();
    }

    /**
     * 原生库版本
     *
     * @return 版本串
     */
    public static String version() {
        ensureLoaded();
        try {
            MemorySegment ptr = (MemorySegment) versionHandle.invokeExact();
            if (ptr.equals(MemorySegment.NULL)) {
                return "";
            }
            return ptr.reinterpret(Long.MAX_VALUE).getString(0);
        } catch (Throwable e) {
            throw new IllegalStateException("读取无头浏览器原生库版本失败", e);
        }
    }

    /**
     * 执行一个原生动作
     *
     * @param action 动作名，如 {@code launch}
     * @param handle 目标句柄；无句柄的动作传 0
     * @param params 参数
     * @return {@code ok} 字段的反序列化结果；动作失败抛 {@link IllegalStateException}
     */
    public static Object call(String action, long handle, Map<String, Object> params) {
        ensureLoaded();
        Map<String, Object> request = new LinkedHashMap<>();
        request.put("action", action);
        if (handle > 0) {
            request.put("handle", handle);
        }
        request.put("params", params == null ? Map.of() : params);
        byte[] payload = Json.toJson(request).getBytes(StandardCharsets.UTF_8);
        try (Arena arena = Arena.ofConfined()) {
            MemorySegment input = arena.allocate(payload.length + 1L);
            MemorySegment.copy(payload, 0, input, ValueLayout.JAVA_BYTE, 0, payload.length);
            input.set(ValueLayout.JAVA_BYTE, payload.length, (byte) 0);
            MemorySegment output = (MemorySegment) callHandle.invokeExact(input);
            if (output.equals(MemorySegment.NULL)) {
                throw new IllegalStateException("无头浏览器原生调用返回空指针: " + action);
            }
            String text;
            try {
                text = output.reinterpret(Long.MAX_VALUE).getString(0);
            } finally {
                freeHandle.invokeExact(output);
            }
            Map<String, Object> response = Json.fromJson(text);
            if (response == null) {
                throw new IllegalStateException("无头浏览器原生调用返回非 JSON: " + action);
            }
            Object error = response.get("error");
            if (error != null) {
                throw new IllegalStateException("无头浏览器原生调用失败: " + error);
            }
            return response.get("ok");
        } catch (IllegalStateException e) {
            throw e;
        } catch (Throwable e) {
            throw new IllegalStateException("无头浏览器原生调用异常: " + action, e);
        }
    }

    /**
     * 确保原生库已加载
     */
    private static void ensureLoaded() {
        if (!LOADED.get()) {
            Throwable error = LOAD_ERROR.get();
            throw new UnsupportedOperationException("无头浏览器原生库未加载: "
                    + (error == null ? "unknown" : error.getMessage()));
        }
    }

    /**
     * 从动作返回值中读取句柄
     *
     * @param value 动作返回值
     * @return 句柄；无法读取时返回 -1
     */
    public static long handleOf(Object value) {
        if (value instanceof Map<?, ?> map && map.get("handle") instanceof Number number) {
            return number.longValue();
        }
        return -1L;
    }
}