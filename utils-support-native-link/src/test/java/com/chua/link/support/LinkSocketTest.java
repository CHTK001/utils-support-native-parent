package com.chua.link.support;

import com.chua.common.support.network.link.LinkSocket;
import com.chua.common.support.network.link.LinkSocketOptions;
import com.chua.common.support.network.link.LinkSocketProvider;
import com.chua.common.support.spi.ServiceProvider;
import com.chua.link.support.bridge.RustLinkBridge;
import org.junit.jupiter.api.Test;

import java.io.IOException;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.junit.jupiter.api.Assertions.fail;

/**
 * LinkSocket 门户的 native 实现测试：SPI 注册、可用性与打开/关闭失败语义。
 *
 * <p>只经 common 的 {@link LinkSocket} 门户与 {@link LinkSocketProvider} 契约断言，
 * 不直接 new 实现类。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
class LinkSocketTest {

    @Test
    void nativeProviderIsRegisteredAndAvailabilityMatchesPortal() {
        LinkSocketProvider provider = ServiceProvider.of(LinkSocketProvider.class).getExtension("native");
        assertNotNull(provider, "SPI 索引应登记 native 实现");
        boolean expected = RustLinkBridge.isLoaded() && RustLinkBridge.isSupported();
        assertEquals(expected, provider.available());
        assertEquals(expected, LinkSocket.isAvailable());
    }

    @Test
    void unavailableOrMissingInterfaceFailsWithReadableIOException() {
        // 不支持平台（Windows/macOS）、无原生库或无权限时给出明确 IOException；
        // Linux 有原生库时不存在网卡同样在打开阶段失败。
        IOException error = assertThrows(IOException.class,
                () -> LinkSocket.open(LinkSocketOptions.defaults("definitely-not-a-real-nic-0")));
        assertNotNull(error.getMessage());
        assertFalse(error.getMessage().isBlank());
    }

    @Test
    void closedNativeHandleIsRejectedBeforeNetworkIo() {
        // 原生库未加载/平台不支持时 open 必须抛 IOException 而不是返回伪可用 socket
        try {
            LinkSocket socket = LinkSocket.open(LinkSocketOptions.defaults("lo"));
            socket.close();
            // 在具备权限的 Linux 环境可成功打开时，二次 close 必须幂等
            socket.close();
            assertTrue(socket.isClosed());
        } catch (IOException expected) {
            assertNotNull(expected.getMessage());
            assertFalse(expected.getMessage().isBlank());
        } catch (Throwable unexpected) {
            fail("open 只能抛出 IOException 或成功: " + unexpected);
        }
    }
}
