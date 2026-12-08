package com.chua.nativesysinformer.support;

import com.chua.common.support.nativeapi.SysInformerSpi;
import com.chua.common.support.spi.annotations.Spi;

/**
 * {@link SysInformerSpi} 的 native 实现。
 *
 * <p>原生库不可用时 {@link #available()} 返回 {@code false}，调用方据此回退到其它
 * 指标来源；本类不在字段初始化阶段抛错，避免把 {@code ExceptionInInitializerError}
 * 漏给业务线程。</p>
 *
 * @author CH
 * @since 4.0.0.52
 */
@Spi("sysinformer")
public final class SysInformerSpiImpl implements SysInformerSpi {

    /**
     * 探测结果：首次构造时尝试调用一次 version。
     */
    private static final boolean AVAILABLE = probe();

    @Override
    public boolean available() {
        return AVAILABLE;
    }

    @Override
    public String call(String op, String argsJson) {
        return SysInformerNative.call(op, argsJson == null || argsJson.isBlank() ? "{}" : argsJson);
    }

    @Override
    public String platform() {
        return AVAILABLE ? SysInformerNative.platform() : "";
    }

    /**
     * 惰性探测原生库是否可用。
     *
     * @return 可用返回 true
     */
    private static boolean probe() {
        try {
            return SysInformerNative.version() != null;
        } catch (Throwable e) {
            return false;
        }
    }
}
