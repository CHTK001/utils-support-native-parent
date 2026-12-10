package com.chua.nativeiperf.support;

import com.sun.jna.Library;
import com.sun.jna.Native;
import com.sun.jna.Platform;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * iPerf 原生桥（chuaiperf + libiperf 3.x）的 JNA 绑定。
 *
 * <p>原生库随本模块 jar 分发，位于 classpath 的 {@code native/iperf/win32-x86-64/}，
 * 由 {@code iperf.index} 列出需要解包的文件。chuaiperf 静态链接 libiperf，
 * 运行时只依赖系统 socket 库。</p>
 *
 * <p>运行时按以下顺序寻找原生库：</p>
 * <ol>
 *     <li>系统属性 {@code chua.iperf.dir} 或环境变量 {@code CHUA_IPERF_DIR} 指定的目录；</li>
 *     <li>classpath 资源 {@code native/iperf/&lt;platform&gt;/} 内的动态库（解包到临时目录）。</li>
 * </ol>
 *
 * <p>加载失败被统一收敛到 {@link #loadError()}（不阻断 JVM 启动），
 * {@link #instance()} 抛出可诊断的 {@link IllegalStateException} 时由调用方降级。</p>
 *
 * @author CH
 * @since 4.0.0.51
 */
public final class IperfBridge {

    /**
     * 原生库所在目录的覆盖属性
     */
    public static final String DIR_PROPERTY = "chua.iperf.dir";

    /**
     * 原生库所在目录的覆盖环境变量
     */
    public static final String DIR_ENV = "CHUA_IPERF_DIR";

    /**
     * 当前平台资源目录：Windows 沿用 JNA 的 win32-x86-64，Unix 用 linux-/darwin- + 架构。
     */
    private static final String PLATFORM_DIR = resolvePlatformDir();

    /**
     * 桥接库文件名
     */
    private static final String LIBRARY_NAME = Platform.isWindows()
            ? "chuaiperf.dll" : (Platform.isMac() ? "libchuaiperf.dylib" : "libchuaiperf.so");

    /**
     * 资源清单文件名（逐行列出需要解包的文件名）
     */
    private static final String INDEX_NAME = "iperf.index";

    /**
     * 资源根目录
     */
    private static final String RESOURCE_ROOT = "/native/iperf/" + PLATFORM_DIR + "/";

    /**
     * 输出缓冲建议长度（C 侧回传统计量行）
     */
    public static final int OUTPUT_BUFFER_SIZE = 512;

    /**
     * native 调用的串行锁（iperf 内部有全局状态，同一进程内必须串行）。
     *
     * <p>用 {@code tryLock} 而不是 {@code synchronized}：调用方可以带超时等待，
     * 避免上一次卡死的调用把后续请求永久堵住。</p>
     */
    public static final java.util.concurrent.locks.ReentrantLock LOCK = new java.util.concurrent.locks.ReentrantLock();

    /**
     * 单例（延迟初始化）
     */
    private static volatile Iperf INSTANCE;

    /**
     * 最近一次加载失败原因
     */
    private static volatile String loadError;

    private IperfBridge() {
    }

    /**
     * 解析当前平台的 native 资源目录。
     *
     * <p>注意 Windows 目录名沿用资源树命名 {@code win32-x86_64}（下划线），
     * 不是 JNA 的 {@code win32-x86-64}（连字符），两者不一致时资源清单找不到。</p>
     *
     * @return 目录名，如 win32-x86_64 / linux-x86_64 / darwin-aarch64
     */
    private static String resolvePlatformDir() {
        if (Platform.isWindows()) {
            return "win32-x86_64";
        }
        return (Platform.isMac() ? "darwin-" : "linux-") + Platform.ARCH;
    }

    /**
     * 获取原生桥实例
     *
     * @return 原生桥接口
     * @throws IllegalStateException 原生库缺失或加载失败
     */
    public static Iperf instance() {
        Iperf iperf = INSTANCE;
        if (iperf != null) {
            return iperf;
        }
        synchronized (IperfBridge.class) {
            if (INSTANCE != null) {
                return INSTANCE;
            }
            try {
                INSTANCE = load();
                loadError = null;
            } catch (Throwable e) {
                loadError = describe(e);
                throw new IllegalStateException("iPerf 原生桥加载失败 - " + loadError, e);
            }
            return INSTANCE;
        }
    }

    /**
     * 原生桥是否可用（不抛异常，供能力探测）
     *
     * @return true 表示已加载
     */
    public static boolean available() {
        try {
            instance();
            return true;
        } catch (Throwable e) {
            return false;
        }
    }

    /**
     * 最近一次加载失败原因
     *
     * @return 失败描述，可用时为 null
     */
    public static String loadError() {
        return loadError;
    }

    /**
     * 发起一次测速（C 侧同步阻塞到测速结束）。
     *
     * @param host     服务器地址
     * @param port     服务器端口
     * @param direction 0 上行（客户端发送），1 下行（反向接收）
     * @param seconds  持续秒数
     * @param out      输出缓冲，长度不小于 {@link #OUTPUT_BUFFER_SIZE}
     * @return 0 成功；负值失败（原因写入 out）
     */
    public static int run(String host, int port, int direction, int seconds, byte[] out) {
        return run(host, port, direction, seconds, 10, out);
    }

    /**
     * 发起一次测速（C 侧同步阻塞到测速结束），可指定连接超时。
     *
     * @param host     服务器地址
     * @param port     服务器端口
     * @param direction 0 上行（客户端发送），1 下行（反向接收）
     * @param seconds  持续秒数
     * @param timeout  连接/总超时秒数（&lt;=0 取 C 侧默认）
     * @param out      输出缓冲，长度不小于 {@link #OUTPUT_BUFFER_SIZE}
     * @return 0 成功；负值失败（原因写入 out）
     */
    public static int run(String host, int port, int direction, int seconds, int timeout, byte[] out) {
        return instance().chua_iperf_run(host, port, direction, seconds, timeout, out, out.length);
    }

    /**
     * 获取桥接版本
     *
     * @return 版本字符串
     */
    public static String version() {
        return instance().chua_iperf_version();
    }

    /**
     * 加载原生库
     *
     * @return 原生桥接口
     * @throws IOException 原生库缺失或解包失败
     */
    private static Iperf load() throws IOException {
        File dir = resolveDir();
        File library = new File(dir, LIBRARY_NAME);
        if (!library.isFile()) {
            throw new IOException("未找到 " + library.getAbsolutePath());
        }
        Map<String, Object> options = new HashMap<>(4);
        options.put(Library.OPTION_STRING_ENCODING, "UTF-8");
        options.put(Library.OPTION_ALLOW_OBJECTS, Boolean.TRUE);
        return Native.load(library.getAbsolutePath(), Iperf.class, options);
    }

    /**
     * 解析原生库目录（外部目录优先，否则解包 classpath 资源）
     *
     * @return 原生库目录
     * @throws IOException 外部目录不存在或解包失败
     */
    private static File resolveDir() throws IOException {
        String external = System.getProperty(DIR_PROPERTY);
        if (external == null || external.trim().isEmpty()) {
            external = System.getenv(DIR_ENV);
        }
        if (external != null && !external.trim().isEmpty()) {
            File dir = new File(external.trim());
            if (dir.isDirectory()) {
                return dir;
            }
            throw new IOException("原生库目录不存在: " + dir.getAbsolutePath());
        }
        return extractResources();
    }

    /**
     * 解包 classpath 中的原生库到临时目录（幂等）
     *
     * @return 解包目录
     * @throws IOException 资源缺失或写入失败
     */
    private static File extractResources() throws IOException {
        File base = new File(System.getProperty("java.io.tmpdir"), "chua-iperf");
        File dir = new File(base, PLATFORM_DIR);
        List<String> names = readIndex();
        if (names.isEmpty()) {
            throw new IOException("缺少原生库资源清单 " + RESOURCE_ROOT + INDEX_NAME);
        }
        if (!dir.isDirectory() && !dir.mkdirs()) {
            throw new IOException("无法创建原生库目录: " + dir.getAbsolutePath());
        }
        for (String name : names) {
            File target = new File(dir, name);
            try (InputStream in = IperfBridge.class.getResourceAsStream(RESOURCE_ROOT + name)) {
                if (in == null) {
                    throw new IOException("缺少原生库资源 " + RESOURCE_ROOT + name);
                }
                // 原生库升级可能是同尺寸但内容不同，必须每次覆盖，避免加载陈旧 DLL
                Path tmp = Files.createTempFile(dir.toPath(), name, ".tmp");
                Files.copy(in, tmp, StandardCopyOption.REPLACE_EXISTING);
                Files.move(tmp, target.toPath(), StandardCopyOption.REPLACE_EXISTING);
            }
        }
        return dir;
    }

    /**
     * 读取资源清单
     *
     * @return 文件名列表
     * @throws IOException 读取失败
     */
    private static List<String> readIndex() throws IOException {
        List<String> names = new ArrayList<>();
        try (InputStream in = IperfBridge.class.getResourceAsStream(RESOURCE_ROOT + INDEX_NAME)) {
            if (in == null) {
                return names;
            }
            byte[] buffer = new byte[8192];
            StringBuilder text = new StringBuilder();
            int read;
            while ((read = in.read(buffer)) > 0) {
                text.append(new String(buffer, 0, read, StandardCharsets.UTF_8));
            }
            for (String line : text.toString().split("\\R")) {
                String name = line.trim();
                if (!name.isEmpty() && !name.startsWith("#")) {
                    names.add(name);
                }
            }
        }
        return names;
    }

    /**
     * 异常描述
     *
     * @param e 异常
     * @return 描述文本
     */
    private static String describe(Throwable e) {
        String message = e.getMessage();
        return message == null || message.isEmpty() ? e.getClass().getSimpleName() : message;
    }

    /**
     * chuaiperf 导出的 C 函数。
     *
     * <p>约定：{@link #chua_iperf_run} 同步阻塞；{@code direction} 0=上行、1=下行；
     * 成功时 out 填 {@code bits=&lt;吞吐bit/s&gt; jit=&lt;抖动ms&gt; loss=&lt;丢包%&gt;}，
     * 失败时填 {@code ERR=&lt;原因&gt;} 且返回负值。</p>
     */
    public interface Iperf extends Library {

        /**
         * 桥接版本
         *
         * @return 版本字符串
         */
        String chua_iperf_version();

        /**
         * 发起一次测速并等待结束
         *
         * @param host     服务器地址
         * @param port     服务器端口
         * @param direction 0 上行，1 下行
         * @param seconds  持续秒数
         * @param timeout  连接/总超时秒数（&lt;=0 取 C 侧默认 10s）
         * @param out      输出缓冲
         * @param outLen   缓冲长度
         * @return 0 成功，负值失败
         */
        int chua_iperf_run(String host, int port, int direction, int seconds, int timeout,
                           byte[] out, int outLen);
    }
}