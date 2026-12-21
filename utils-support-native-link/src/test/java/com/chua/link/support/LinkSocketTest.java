package com.chua.link.support;

import org.junit.jupiter.api.Test;

import java.io.IOException;
import java.util.List;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.junit.jupiter.api.Assertions.fail;

/**
 * LinkSocket 门户测试：选项校验、网卡枚举与不可用/不存在网卡的失败语义。
 *
 * @author CH
 * @since 4.0.0.43
 */
class LinkSocketTest {

    @Test
    void optionsDefaultsAndValidation() {
        LinkSocketOptions defaults = LinkSocketOptions.defaults("eth0");
        assertEquals("eth0", defaults.deviceName());
        assertEquals(LinkEtherType.ALL, defaults.etherType());
        assertFalse(defaults.promiscuous());
        assertEquals(0, defaults.readTimeoutMillis());

        LinkSocketOptions built = LinkSocketOptions.builder()
                .deviceName(" eth0 ")
                .etherType(LinkEtherType.ARP)
                .promiscuous(true)
                .readTimeoutMillis(500)
                .build();
        assertEquals("eth0", built.deviceName());
        assertEquals(LinkEtherType.ARP, built.etherType());
        assertTrue(built.promiscuous());
        assertEquals(500, built.readTimeoutMillis());

        assertThrows(IllegalArgumentException.class, () -> new LinkSocketOptions(" ", 0x0800, false, 0));
        assertThrows(IllegalArgumentException.class, () -> new LinkSocketOptions("eth0", -1, false, 0));
        assertThrows(IllegalArgumentException.class, () -> new LinkSocketOptions("eth0", 0x0800, false, -1));
    }

    @Test
    void devicesCanBeListedAndLookedUp() {
        List<LinkDevice> devices = LinkDevice.list();
        assertNotNull(devices);
        for (LinkDevice device : devices) {
            assertNotNull(device.name());
            assertFalse(device.name().isBlank());
            assertTrue(device.index() >= 0);
            if (device.macAddress() != null) {
                assertNotNull(device.requireMacAddress());
            }
        }
        assertEquals(null, LinkDevice.find("definitely-not-a-real-nic-0"));
        if (!devices.isEmpty()) {
            LinkDevice first = devices.get(0);
            LinkDevice found = LinkDevice.find(first.name());
            assertNotNull(found);
            assertEquals(first.name(), found.name());
            assertEquals(first.index(), found.index());
        }
    }

    @Test
    void unavailableOrMissingInterfaceFailsWithReadableIOException() {
        // 不支持平台（Windows/macOS）或无原生库时给出明确 IOException；
        // Linux 有原生库时不存在网卡同样在打开阶段失败。
        boolean available = LinkSocket.isAvailable();
        IOException error = assertThrows(IOException.class,
                () -> LinkSocket.open(LinkSocketOptions.defaults("definitely-not-a-real-nic-0")));
        assertNotNull(error.getMessage());
        assertFalse(error.getMessage().isBlank());
        if (!available) {
            assertTrue(error.getMessage().contains("不支持") || error.getMessage().contains("原生库")
                    || error.getMessage().contains("网卡"), error.getMessage());
        }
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
        } catch (Throwable unexpected) {
            fail("open 只能抛出 IOException 或成功: " + unexpected);
        }
    }
}
