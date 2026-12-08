package com.chua.headless.support.spider;

import com.chua.common.support.browser.BrowserEngine;
import com.chua.common.support.spi.annotations.ConditionalOnClass;
import com.chua.common.support.spi.annotations.Spi;
import com.chua.crawler.support.BrowserSpiderParser;

/**
 * Rust 无头浏览器解析器
 *
 * <p>基于 {@link BrowserEngine} 契约驱动 {@code headless_rust} 原生库，把已抓到的 HTML
 * 交给真实浏览器重新渲染；解析逻辑在 {@link BrowserSpiderParser}，本类只声明 SPI 名称与默认引擎。</p>
 *
 * <p>SPI 名称：{@code headless}。用完调用 {@link #close()} 释放浏览器进程。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Spi("headless")
@ConditionalOnClass("java.lang.foreign.Linker")
public class HeadlessParser extends BrowserSpiderParser {

    /**
     * 默认构造器：使用 Rust 无头浏览器引擎
     */
    public HeadlessParser() {
        super(BrowserEngine.of("headless"));
    }
}