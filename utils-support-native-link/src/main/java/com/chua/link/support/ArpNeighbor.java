package com.chua.link.support;

/**
 * 邻居条目（原生邻居表返回值的反序列化载体）。
 *
 * <p>用普通类而不是 record：Jackson 反序列化需要无参构造 + setter，
 * 而本模块不引入 Lombok，故手写。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
public class ArpNeighbor {

    /**
     * IPv4 点分十进制。
     */
    private String ip;

    /**
     * MAC 地址（{@code aa:bb:cc:dd:ee:ff}）；平台未提供时为空串。
     */
    private String mac;

    /**
     * 无参构造（Jackson 反序列化需要）。
     */
    public ArpNeighbor() {
    }

    /**
     * 全参构造。
     *
     * @param ip  IPv4
     * @param mac MAC
     */
    public ArpNeighbor(String ip, String mac) {
        this.ip = ip;
        this.mac = mac;
    }

    /**
     * 获取 IPv4。
     *
     * @return IPv4 点分十进制
     */
    public String getIp() {
        return ip;
    }

    /**
     * 设置 IPv4。
     *
     * @param ip IPv4 点分十进制
     */
    public void setIp(String ip) {
        this.ip = ip;
    }

    /**
     * 获取 MAC。
     *
     * @return MAC
     */
    public String getMac() {
        return mac;
    }

    /**
     * 设置 MAC。
     *
     * @param mac MAC
     */
    public void setMac(String mac) {
        this.mac = mac;
    }
}
