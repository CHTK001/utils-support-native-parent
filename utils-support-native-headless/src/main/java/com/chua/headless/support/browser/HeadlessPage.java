package com.chua.headless.support.browser;

import com.chua.common.support.browser.BrowserPage;
import com.chua.common.support.lang.json.Json;
import com.chua.common.support.utils.StringUtils;
import com.chua.headless.support.HeadlessRustBridge;
import lombok.extern.slf4j.Slf4j;

import java.net.URI;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CopyOnWriteArrayList;

/**
 * Rust 无头浏览器页面
 *
 * <p>每个实例对应原生库中的一个页面句柄。JavaScript 求值、导航、截图、元素查询与点击
 * 走原生动作；Cookie 只能通过 {@code document.cookie} 写入非 HttpOnly 项，
 * 额外请求头与网络响应拦截不在当前原生动作集内。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Slf4j
final class HeadlessPage implements BrowserPage {

    /**
     * 页面句柄
     */
    private final long handle;

    /**
     * 待注入 Cookie（按域分组）
     */
    private final List<CookieEntry> cookieEntries = new CopyOnWriteArrayList<>();

    /**
     * 是否已关闭
     */
    private volatile boolean closed;

    /**
     * 构造页面
     *
     * @param handle 原生页面句柄
     */
    HeadlessPage(long handle) {
        this.handle = handle;
    }

    @Override
    public String url() {
        return stringValue(HeadlessRustBridge.call("url", handle, Map.of()));
    }

    @Override
    public String title() {
        return stringValue(HeadlessRustBridge.call("title", handle, Map.of()));
    }

    @Override
    public String content() {
        Object value = evaluateJson("document.documentElement ? document.documentElement.outerHTML : ''", false);
        return value == null ? null : String.valueOf(value);
    }

    @Override
    public void navigate(String url) {
        ensureOpen();
        var params = new LinkedHashMap<String, Object>();
        params.put("url", url);
        params.put("timeout", 60000L);
        HeadlessRustBridge.call("gotoPage", handle, params);
        applyPendingCookies(url);
    }

    @Override
    public String evaluate(String expression, boolean awaitPromise) {
        return stringValue(evaluateValue(expression, null));
    }

    @Override
    public Object evaluateJson(String expression, boolean awaitPromise) {
        return evaluateValue(expression, null);
    }

    @Override
    public Object evaluateJson(String expression, Object arg, boolean awaitPromise) {
        return evaluateValue(expression, arg);
    }

    /**
     * 执行 JavaScript 并返回原始值
     *
     * <p>原生动作始终等待 Promise，{@code awaitPromise} 参数不参与分派。</p>
     *
     * @param expression 表达式
     * @param arg        实参
     * @return 原始值
     */
    private Object evaluateValue(String expression, Object arg) {
        ensureOpen();
        var params = new LinkedHashMap<String, Object>();
        params.put("expression", expression);
        params.put("arg", arg);
        Object result = HeadlessRustBridge.call("evaluate", handle, params);
        return result instanceof Map<?, ?> map ? map.get("value") : null;
    }

    @Override
    public void setCookies(Map<String, String> cookies, String domain) {
        if (cookies == null || cookies.isEmpty()) {
            return;
        }
        cookieEntries.add(new CookieEntry(domain, new LinkedHashMap<>(cookies)));
    }

    @Override
    public void setCookiesForUrl(Map<String, String> cookies, String url) {
        if (cookies == null || cookies.isEmpty()) {
            return;
        }
        String host = hostOf(url);
        setCookies(cookies, host == null ? null : "." + host);
    }

    @Override
    public void setExtraHeaders(Map<String, String> headers) {
        // 原生动作集不含 Network.setExtraHTTPHeaders；保留接口语义并给出可读提示
        log.debug("[headless] 当前原生动作集不支持额外请求头，已忽略 {} 项", headers == null ? 0 : headers.size());
    }

    @Override
    public Map<String, String> cookies() {
        Object value = evaluateJson("(function () { var o = {}; document.cookie.split(';').forEach(function (p) {"
                + " var i = p.indexOf('='); if (i > 0) { o[p.slice(0, i).trim()] = p.slice(i + 1).trim(); } });"
                + " return o; })()", false);
        var result = new LinkedHashMap<String, String>();
        if (value instanceof Map<?, ?> map) {
            map.forEach((key, item) -> result.put(String.valueOf(key), item == null ? "" : String.valueOf(item)));
        }
        return result;
    }

    @Override
    public boolean waitForSelector(String selector, long timeoutMillis) {
        if (StringUtils.isBlank(selector)) {
            return false;
        }
        try {
            var params = new LinkedHashMap<String, Object>();
            params.put("selector", selector);
            params.put("timeout", Math.max(timeoutMillis, 0L));
            HeadlessRustBridge.call("waitForSelector", handle, params);
            return true;
        } catch (Exception e) {
            return false;
        }
    }

    @Override
    public void click(String selector) {
        ensureOpen();
        if (StringUtils.isBlank(selector)) {
            throw new IllegalArgumentException("selector 不能为空");
        }
        Object found = HeadlessRustBridge.call("querySelector", handle, Map.of("selector", selector));
        long element = HeadlessRustBridge.handleOf(found);
        if (element <= 0) {
            throw new IllegalStateException("元素不存在: " + selector);
        }
        try {
            HeadlessRustBridge.call("click", element, Map.of());
        } finally {
            HeadlessRustBridge.call("close", element, Map.of());
        }
    }

    @Override
    public void focus(String selector) {
        if (StringUtils.isBlank(selector)) {
            throw new IllegalArgumentException("selector 不能为空");
        }
        Object applied = evaluateJson("(function () { var el = document.querySelector(" + Json.toJson(selector) + ");"
                + " if (!el) { return false; } el.scrollIntoView({ block: 'center', inline: 'center' });"
                + " el.focus(); return true; })()", false);
        if (!Boolean.TRUE.equals(applied)) {
            throw new IllegalStateException("元素不存在: " + selector);
        }
    }

    @Override
    public byte[] screenshot(boolean fullPage) {
        ensureOpen();
        Object value = HeadlessRustBridge.call("screenshot", handle, Map.of("fullPage", fullPage));
        if (!(value instanceof Map<?, ?> map) || !(map.get("pngBase64") instanceof String base64)) {
            throw new IllegalStateException("无头浏览器截图返回无效结果");
        }
        return Base64.getDecoder().decode(base64);
    }

    @Override
    public int fetchStream(String method, String url, String body, Map<String, String> headers,
                           long timeoutMs, FetchSink sink) {
        ensureOpen();
        String script = "(async (args) => {"
                + " const resp = await fetch(args.url, { method: args.method, headers: args.headers,"
                + " body: args.body ? args.body : undefined, credentials: 'include' });"
                + " const text = await resp.text();"
                + " return { status: resp.status, text: text }; })";
        var args = new LinkedHashMap<String, Object>();
        args.put("method", method == null ? "GET" : method);
        args.put("url", url);
        args.put("body", body == null ? "" : body);
        args.put("headers", headers == null ? new LinkedHashMap<>() : new LinkedHashMap<>(headers));
        Object value = evaluateJson(script, args, true);
        if (!(value instanceof Map<?, ?> map)) {
            throw new IllegalStateException("无头浏览器内请求未返回有效结果");
        }
        int status = map.get("status") instanceof Number number ? number.intValue() : 0;
        String text = map.get("text") instanceof String string ? string : "";
        if (sink != null) {
            sink.onStatus(status);
            if (!text.isEmpty()) {
                sink.onChunk(text);
            }
        }
        return status;
    }

    @Override
    public void reload() {
        ensureOpen();
        HeadlessRustBridge.call("reload", handle, Map.of());
    }

    @Override
    public void goBack() {
        ensureOpen();
        HeadlessRustBridge.call("goBack", handle, Map.of());
    }

    @Override
    public void goForward() {
        ensureOpen();
        HeadlessRustBridge.call("goForward", handle, Map.of());
    }

    @Override
    public void clearCookies() {
        evaluate("(function () { document.cookie.split(';').forEach(function (p) {"
                + " var name = p.split('=')[0].trim(); if (name) {"
                + " document.cookie = name + '=; path=/; expires=Thu, 01 Jan 1970 00:00:00 GMT'; } }); })()", false);
    }

    @Override
    public void close() {
        if (closed) {
            return;
        }
        closed = true;
        try {
            HeadlessRustBridge.call("close", handle, Map.of());
        } catch (Exception e) {
            log.debug("[headless] 关闭页面失败: {}", e.getMessage());
        }
    }

    /**
     * 把已登记的 Cookie 写入当前页面并重新加载
     *
     * @param url 当前地址
     */
    private void applyPendingCookies(String url) {
        String host = hostOf(url);
        if (host == null || cookieEntries.isEmpty()) {
            return;
        }
        int applied = 0;
        for (CookieEntry entry : cookieEntries) {
            if (!domainMatches(host, entry.domain)) {
                continue;
            }
            for (Map.Entry<String, String> cookie : entry.cookies.entrySet()) {
                StringBuilder text = new StringBuilder(cookie.getKey()).append('=').append(cookie.getValue())
                        .append("; path=/");
                if (StringUtils.isNotBlank(entry.domain)) {
                    text.append("; domain=").append(entry.domain);
                }
                Object result = evaluateJson("(function () { try { document.cookie = "
                        + Json.toJson(text.toString()) + "; return 1; } catch (e) { return 0; } })()", false);
                if (result instanceof Number number && number.intValue() == 1) {
                    applied++;
                }
            }
        }
        if (applied > 0) {
            HeadlessRustBridge.call("reload", handle, Map.of());
        }
    }

    /**
     * 判断域名是否匹配当前主机
     *
     * @param host   当前主机
     * @param domain Cookie 域，可带前导点
     * @return true 表示匹配
     */
    private static boolean domainMatches(String host, String domain) {
        if (StringUtils.isBlank(domain)) {
            return true;
        }
        String normalized = domain.startsWith(".") ? domain.substring(1) : domain;
        return host.equals(normalized) || host.endsWith("." + normalized);
    }

    /**
     * 解析 URL 的主机名
     *
     * @param url 地址
     * @return 主机名，无法解析时为 null
     */
    private static String hostOf(String url) {
        try {
            URI uri = URI.create(url);
            return uri.getHost();
        } catch (Exception e) {
            return null;
        }
    }

    /**
     * 把动作返回值转成字符串
     *
     * @param value 动作返回值
     * @return 字符串
     */
    private static String stringValue(Object value) {
        if (value instanceof Map<?, ?> map) {
            Object raw = map.get("value");
            return raw == null ? null : String.valueOf(raw);
        }
        return value == null ? null : String.valueOf(value);
    }

    /**
     * 确保页面未关闭
     */
    private void ensureOpen() {
        if (closed) {
            throw new IllegalStateException("页面已关闭");
        }
    }

    /**
     * Cookie 分组
     *
     * @param domain  Cookie 域
     * @param cookies 键值对
     */
    private record CookieEntry(String domain, Map<String, String> cookies) {
    }
}