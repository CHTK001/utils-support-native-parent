"""image_processor 冒烟：真加载动态库并按 C ABI 调用。

用法：`python3 -X utf8 smoke.py <动态库路径>`

覆盖四条真调用：
  1) image_processor_abi_version() == 2
  2) process_image（malloc 协议）做 resize，输出是可解码 PNG
  3) free_result 释放后不崩（再释放 null 必须安全）
  4) process_image_shared 的「容量不足」契约：小缓冲返回负值，扩到正好后成功
  5) 未知 op 必须被显式拒绝，而不是伪造一张原图

判据是「功能跑通」，不是「符号存在」——符号存在但库跑不起来的情况本仓踩过多次。
"""

import ctypes
import json
import pathlib
import struct
import sys
import zlib


def tiny_png(width=64, height=64):
    """构造一张纯色 PNG（不依赖 Pillow）。"""
    raw = b""
    for _ in range(height):
        raw += b"\x00" + bytes([200, 40, 40]) * width

    def chunk(tag, payload):
        body = tag + payload
        return struct.pack(">I", len(payload)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def png_size(data):
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        return None
    return struct.unpack(">II", data[16:24])


def main():
    if len(sys.argv) < 2:
        print("usage: smoke.py <path-to-image_processor-lib>")
        return 2
    DLL = pathlib.Path(sys.argv[1])
    assert DLL.exists(), f"missing dll: {DLL}"
    lib = ctypes.CDLL(str(DLL))
    lib.image_processor_abi_version.restype = ctypes.c_int
    lib.process_image.restype = ctypes.c_void_p
    lib.process_image.argtypes = [ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p]
    lib.process_image_shared.restype = ctypes.c_int64
    lib.process_image_shared.argtypes = [
        ctypes.c_char_p, ctypes.c_size_t, ctypes.c_char_p, ctypes.c_char_p, ctypes.c_size_t
    ]
    lib.free_result.argtypes = [ctypes.c_void_p]

    failures = 0

    abi = lib.image_processor_abi_version()
    if abi == 2:
        print(f"ASSERT ok   abi_version = {abi}")
    else:
        print(f"ASSERT FAIL abi_version = {abi}, expected 2")
        failures += 1

    src = tiny_png(64, 64)
    params = json.dumps({"op": "resize", "width": 32, "height": 32}).encode()

    ptr = lib.process_image(src, len(src), params)
    if not ptr:
        print("ASSERT FAIL process_image 返回空指针")
        return 1
    print(f"ASSERT ok   process_image 返回非空 (ptr={ptr:#x})")
    # 前 4 字节小端长度 + PNG 数据
    header = ctypes.string_at(ptr, 4)
    n = struct.unpack("<I", header)[0]
    out = ctypes.string_at(ptr + 4, n)
    size = png_size(out)
    if size == (32, 32):
        print(f"ASSERT ok   process_image resize 输出 PNG {size[0]}x{size[1]}（{n} 字节）")
    else:
        print(f"ASSERT FAIL process_image 输出尺寸 {size}，期望 (32, 32)")
        failures += 1
    lib.free_result(ptr)
    print("ASSERT ok   free_result 释放成功")
    # 释放后再释放 null 必须安全（指针已交回 Rust，这里只验 null 分支不崩）
    lib.free_result(None)

    # 共享协议：先用小缓冲拿「容量不足」的负值
    small = ctypes.create_string_buffer(8)
    ret = lib.process_image_shared(src, len(src), params, small, 8)
    if ret < 0:
        print(f"ASSERT ok   process_image_shared 容量不足返回 {ret}（需要 {-ret} 字节）")
    else:
        print(f"ASSERT FAIL process_image_shared 容量不足时返回 {ret}，期望负值")
        failures += 1

    buf = ctypes.create_string_buffer(max(1, -ret))
    ret2 = lib.process_image_shared(src, len(src), params, buf, len(buf))
    if ret2 > 0:
        size2 = png_size(buf.raw[:ret2])
        if size2 == (32, 32):
            print(f"ASSERT ok   process_image_shared 扩容后成功 {ret2} 字节，{size2[0]}x{size2[1]}")
        else:
            print(f"ASSERT FAIL process_image_shared 输出尺寸 {size2}，期望 (32, 32)")
            failures += 1
    else:
        print(f"ASSERT FAIL process_image_shared 扩容后返回 {ret2}")
        failures += 1

    # 未知 op 必须被显式拒绝（返回空指针，而不是伪造一张原图）
    bad = lib.process_image(src, len(src), json.dumps({"op": "__nope__"}).encode())
    if not bad:
        print("ASSERT ok   未知 op 被拒绝（空指针）")
    else:
        print("ASSERT FAIL 未知 op 返回了非空结果")
        lib.free_result(bad)
        failures += 1

    if failures:
        print(f"IMAGE_PROCESSOR_SMOKE_FAILED failures={failures}")
        return 1
    print("IMAGE_PROCESSOR_SMOKE_OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
