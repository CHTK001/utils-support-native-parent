package com.chua.headless.support.browser;

import com.chua.common.support.browser.BrowserEngine;
import com.chua.common.support.browser.BrowserOptions;
import com.chua.common.support.browser.BrowserPage;
import com.chua.common.support.spi.annotations.ConditionalOnClass;
import com.chua.common.support.spi.annotations.Spi;
import com.chua.common.support.utils.StringUtils;
import com.chua.headless.support.HeadlessRustBridge;
import lombok.extern.slf4j.Slf4j;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * 基于 Rust 原生库的无头浏览器引擎
 *
 * <p>通过 {@link HeadlessRustBridge} 调用 {@code headless_rust} 动态库，
 * 由 Rust 侧的 chromiumoxide 经 CDP 驱动本机 Chromium；不依赖 Playwright / Jvppeteer。</p>
 *
 * <p>SPI 名称：{@code headless}。浏览器进程在第一次 {@link #openPage(BrowserOptions)}
 * 时启动，{@link #close()} 时退出。</p>
 *
 * <p>当前原生动作集不含 Cookie 写入、额外请求头与网络响应拦截：
 * {@link BrowserPage#setCookies(Map, String)} 只能写入非 HttpOnly Cookie，
 * {@link BrowserPage#waitForResponse(String, long, Runnable)} 不支持。
 * 需要完整 Cookie / 响应拦截能力时请改用 {@code cdp} 或 {@code playwright} 引擎。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Slf4j
@Spi("headless")
@ConditionalOnClass("java.lang.foreign.Linker")
public class HeadlessBrowserEngine implements BrowserEngine {

    /**
     * 浏览器句柄
     */
    private long browserHandle = -1L;

    /**
     * 是否已关闭
     */
    private volatile boolean closed;

    /**
     * 启动锁
     */
    private final Object launchLock = new Object();

    /**
     * 打开一个页面
     *
     * @param options 启动参数，为空时使用默认值
     * @return 页面
     */
    @Override
    public BrowserPage openPage(BrowserOptions options) {
        long browser = browserHandle(options);
        long context = HeadlessRustBridge.handleOf(
                HeadlessRustBridge.call("newContext", browser, Map.of()));
        if (context <= 0) {
            throw new IllegalStateException("无头浏览器创建上下文失败");
        }
        long page = HeadlessRustBridge.handleOf(
                HeadlessRustBridge.call("newPage", context, Map.of()));
        if (page <= 0) {
            throw new IllegalStateException("无头浏览器创建页面失败");
        }
        if (options != null && options.getWidth() > 0 && options.getHeight() > 0) {
            var viewport = new LinkedHashMap<String, Object>();
            viewport.put("width", options.getWidth());
            viewport.put("height", options.getHeight());
            HeadlessRustBridge.call("setViewportSize", page, viewport);
        }
        return new HeadlessPage(page);
    }

    /**
     * 确保浏览器已启动
     *
     * @param options 启动参数
     * @return 浏览器句柄
     */
    private long browserHandle(BrowserOptions options) {
        synchronized (launchLock) {
            if (closed) {
                throw new IllegalStateException("无头浏览器引擎已关闭");
            }
            if (browserHandle > 0) {
                return browserHandle;
            }
            var params = new LinkedHashMap<String, Object>();
            params.put("headless", options == null || options.isHeadless());
            List<String> args = new ArrayList<>();
            if (options != null) {
                if (StringUtils.isNotBlank(options.getExecutablePath())) {
                    params.put("executablePath", options.getExecutablePath());
                }
                if (options.getArgs() != null) {
                    args.addAll(options.getArgs());
                }
                if (StringUtils.isNotBlank(options.getProxy())) {
                    args.add("--proxy-server=" + options.getProxy());
                }
                if (StringUtils.isNotBlank(options.getUserAgent())) {
                    args.add("--user-agent=" + options.getUserAgent());
                }
            }
            if (!args.isEmpty()) {
                params.put("args", args);
            }
            Object value = HeadlessRustBridge.call("launch", 0, params);
            browserHandle = HeadlessRustBridge.handleOf(value);
            if (browserHandle <= 0) {
                throw new IllegalStateException("无头浏览器启动失败");
            }
            log.info("[headless] 浏览器已启动，句柄={}", browserHandle);
            return browserHandle;
        }
    }

    /**
     * 关闭引擎，释放浏览器进程
     */
    @Override
    public void close() {
        synchronized (launchLock) {
            if (closed) {
                return;
            }
            closed = true;
            if (browserHandle > 0) {
                try {
                    HeadlessRustBridge.call("close", browserHandle, Map.of());
                } catch (Exception e) {
                    log.warn("[headless] 关闭浏览器失败: {}", e.getMessage());
                } finally {
                    browserHandle = -1L;
                }
            }
        }
    }
}