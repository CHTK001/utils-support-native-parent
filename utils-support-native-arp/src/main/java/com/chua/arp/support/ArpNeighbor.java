package com.chua.arp.support;

import lombok.Data;
import lombok.NoArgsConstructor;

/**
 * ARP 邻居条目（JNI 返回值的反序列化载体）。
 *
 * <p>Maven 的 {@code -parameters} 与 Jackson 都要求有可用的构造器，
 * 因此这里保留无参构造，不使用 record（Jackson 反序列化 record 需要
 * 完整的参数名元数据，跨 JNI/JSON 边界不够稳）。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
@Data
@NoArgsConstructor
public class ArpNeighbor {

    /**
     * IPv4 地址（点分十进制）。
     */
    private String ip;

    /**
     * MAC 地址（aa:bb:cc:dd:ee:ff）。
     */
    private String mac;
}
