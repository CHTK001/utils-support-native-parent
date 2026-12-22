#!/usr/bin/env python3
"""perf.snapshot 四平台冒烟验收（GitHub Actions 专用，Windows / Linux / macOS 通用）。

用法：
  python3 -X utf8 perf_snapshot_smoke.py <动态库路径> --platform windows|linux|macos [--max-ms 8000]

断言（失败退出码 1）：
  * 信封 ok == true，source == local-<platform>；
  * cpu：vendor 非空、logicalCores >= 1、coreUsage 非空、instructionSets 非空；
  * memory：totalBytes > 0、availableBytes > 0、hardwareReservedBytes 非 null；
  * disks：至少 1 块，device 非空、sizeBytes > 0；
  * nets：至少 1 个，rxKbps/txKbps 非 null；
  * 平台专项：windows 断言 l1Kb > 0 与首盘 logicalSectorBytes > 0；linux 断言首盘 logicalSectorBytes > 0；
  * 耗时 <= --max-ms（防回归到「靠外部命令慢慢采集」）。

其余字段只打印不断言（平台不暴露时为 null 属预期，见 README 字段边界）。
"""
import argparse
import ctypes
import json
import sys
import time


def call(lib, op, args=None):
    payload = json.dumps(args or {}).encode("utf-8")
    ptr = lib.sysinformer_call(op.encode("utf-8"), payload)
    if not ptr:
        return None, "sysinformer_call 返回空指针"
    try:
        raw = ctypes.cast(ptr, ctypes.c_char_p).value.decode("utf-8", "replace")
    finally:
        lib.sysinformer_free_string(ptr)
    try:
        return json.loads(raw), None
    except Exception as exc:  # noqa: BLE001
        return None, f"信封不是合法 JSON ({exc})，前 200 字符: {raw[:200]!r}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("lib")
    ap.add_argument("--platform", required=True, choices=["windows", "linux", "macos"])
    ap.add_argument("--max-ms", type=int, default=0)
    args = ap.parse_args()

    lib = ctypes.CDLL(args.lib)
    lib.sysinformer_call.restype = ctypes.c_void_p
    lib.sysinformer_call.argtypes = [ctypes.c_char_p, ctypes.c_char_p]
    lib.sysinformer_free_string.argtypes = [ctypes.c_void_p]

    failures = []

    def fail(msg):
        failures.append(msg)
        print(f"ASSERT FAIL {msg}")

    def ok(msg):
        print(f"ASSERT ok   {msg}")

    t0 = time.time()
    env, err = call(lib, "perf.snapshot", {})
    ms = int((time.time() - t0) * 1000)
    print(f"       perf.snapshot took {ms} ms")
    if err:
        fail(f"perf.snapshot: {err}")
        print("PERF_SNAPSHOT_SMOKE_FAILED failures=%d" % len(failures))
        sys.exit(1)
    if env.get("ok") is not True:
        fail(f"perf.snapshot ok != true: {env.get('error')}")
        print("PERF_SNAPSHOT_SMOKE_FAILED failures=%d" % len(failures))
        sys.exit(1)

    d = env.get("data") or {}
    src = d.get("source")
    if src == f"local-{args.platform}":
        ok(f"source = {src}")
    else:
        fail(f"source = {src!r}, expected local-{args.platform}")

    # collectedAt：native 应带真实采集时间戳（YYYY-MM-DDTHH:MM:SSZ），非空且形如 ISO。
    # （spring-support NativePerfCollector 会按本机时区覆盖，这里保证 native 独立契约自洽）
    cat = d.get("collectedAt")
    import re as _re
    if cat and _re.match(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$", str(cat)):
        ok(f"collectedAt = {cat}")
    else:
        fail(f"collectedAt 非法或缺失: {cat!r}")

    # ---------------- cpu ----------------
    cpu = d.get("cpu") or {}
    vendor = cpu.get("vendor")
    logical = cpu.get("logicalCores") or 0
    if vendor and logical >= 1:
        ok(
            f"cpu vendor={vendor} family={cpu.get('family')} model={cpu.get('model')} "
            f"stepping={cpu.get('stepping')} microcode={cpu.get('microcode')}"
        )
    else:
        fail(f"cpu 基础字段缺失: vendor={vendor!r} logicalCores={cpu.get('logicalCores')!r}")
    core_usage = cpu.get("coreUsage") or []
    instr = cpu.get("instructionSets") or []
    if core_usage:
        ok(f"cpu.coreUsage n={len(core_usage)} (logicalCores={logical}) first={core_usage[0]}")
    else:
        fail("cpu.coreUsage 为空")
    if instr:
        ok(f"cpu.instructionSets n={len(instr)} sample={instr[:6]}")
    else:
        fail("cpu.instructionSets 为空")
    print(
        "       perf.cpu sockets=%s cores=%s/%s baseMhz=%s maxMhz=%s curMhz=%s avgMhz=%s "
        "l1/l2/l3=%s/%s/%s kernel=%s coreKernel=%s temp=%s/%s coreTemps=%s volt=%s power=%s"
        % (
            cpu.get("sockets"), cpu.get("physicalCores"), cpu.get("logicalCores"),
            cpu.get("baseMhz"), cpu.get("maxFreqMhz"), cpu.get("currentMhz"), cpu.get("avgFreqMhz"),
            cpu.get("l1Kb"), cpu.get("l2Kb"), cpu.get("l3Kb"), cpu.get("kernelPercent"),
            len(cpu.get("coreKernel") or []), cpu.get("temperatureC"), cpu.get("temperatureLimitC"),
            len(cpu.get("coreTempsC") or []), cpu.get("coreVoltageV"), cpu.get("powerW"),
        )
    )

    # ---------------- memory ----------------
    mem = d.get("memory") or {}
    if (mem.get("totalBytes") or 0) > 0 and (mem.get("availableBytes") or 0) > 0:
        ok(
            f"memory total={mem.get('totalBytes')} avail={mem.get('availableBytes')} "
            f"reserved={mem.get('hardwareReservedBytes')} cache={mem.get('cacheBytes')} "
            f"compressed={mem.get('compressedBytes')} committed={mem.get('committedBytes')}"
        )
    else:
        fail(f"memory total/available 无效: total={mem.get('totalBytes')!r} avail={mem.get('availableBytes')!r}")
    if mem.get("hardwareReservedBytes") is None:
        fail("memory.hardwareReservedBytes 为 null")

    # ---------------- disks ----------------
    disks = d.get("disks") or []
    if disks:
        ok(f"disks n={len(disks)}")
        for dk in disks[:4]:
            print(
                "       disk device=%s model=%s fw=%s serial=%s bus=%s media=%s pt=%s health=%s "
                "vols=%s size=%s sectors=%s/%s temp=%s/%s wear=%s poh=%s cycles=%s "
                "active=%s avgMs=%s rKbps=%s wKbps=%s rtotal=%s wtotal=%s"
                % (
                    dk.get("device"), dk.get("model"), dk.get("firmware"), dk.get("serial"),
                    dk.get("busType"), dk.get("mediaType"), dk.get("partitionStyle"), dk.get("health"),
                    dk.get("volumes"), dk.get("sizeBytes"), dk.get("logicalSectorBytes"),
                    dk.get("physicalSectorBytes"), dk.get("temperatureC"), dk.get("temperatureMaxC"),
                    dk.get("wearPercent"), dk.get("powerOnHours"), dk.get("powerCycles"),
                    dk.get("activePercent"), dk.get("avgResponseMs"), dk.get("readKbps"),
                    dk.get("writeKbps"), dk.get("readTotalBytes"), dk.get("writeTotalBytes"),
                )
            )
        first = disks[0]
        if not first.get("device"):
            fail("disk[0].device 为空")
        if (first.get("sizeBytes") or 0) <= 0:
            fail(f"disk[0].sizeBytes 无效: {first.get('sizeBytes')!r}")
        if args.platform in ("windows", "linux") and (first.get("logicalSectorBytes") or 0) <= 0:
            fail(f"disk[0].logicalSectorBytes 无效: {first.get('logicalSectorBytes')!r}")
        if not (first.get("volumes") or []):
            fail("disk[0].volumes 为空（首盘至少应有一个挂载点/盘符）")
        else:
            ok(f"disk[0].volumes = {first.get('volumes')}")
        # NVMe SMART 合理性：仅在字段非 null 时校验（VM/无 SMART 盘不报，避免误杀；
        # 真实 NVMe 盘或 root Linux 填充后即可捕捉越界/垃圾值，保护 perf.rs::apply_nvme_* 解析）
        nvme_checked = 0
        for dk in disks:
            if dk.get("busType") != "NVMe":
                continue
            for key, lo, hi in (
                ("temperatureC", -20.0, 150.0), ("temperatureMaxC", -20.0, 150.0),
                ("criticalTemperatureC", -20.0, 200.0),
                ("sensor1C", -20.0, 150.0), ("sensor2C", -20.0, 150.0),
                ("wearPercent", 0.0, 255.0),
                ("sparePercent", 0.0, 100.0), ("spareThresholdPercent", 0.0, 100.0),
            ):
                val = dk.get(key)
                if val is not None and not (lo <= float(val) <= hi):
                    fail(f"{dk.get('device')} NVMe {key} 越界: {val!r} 不在 [{lo},{hi}]")
            for key in ("powerOnHours", "powerCycles", "unsafeShutdowns",
                        "mediaErrors", "errorLogEntries"):
                val = dk.get(key)
                if val is not None and int(val) < 0:
                    fail(f"{dk.get('device')} NVMe {key} 为负: {val!r}")
            if any(dk.get(k) is not None for k in ("wearPercent", "powerOnHours", "criticalTemperatureC")):
                nvme_checked += 1
        if nvme_checked:
            ok(f"NVMe SMART 合理性已校验（{nvme_checked} 块盘带 SMART 数据）")
    else:
        fail("disks 为空")

    # ---------------- gpus / batteries / nets ----------------
    gpus = d.get("gpus") or []
    bats = d.get("batteries") or []
    nets = d.get("nets") or []
    print(f"       perf.gpus n={len(gpus)} batteries n={len(bats)} nets n={len(nets)}")
    for g in gpus[:3]:
        print(
            "       gpu name=%s vendor=%s driver=%s date=%s usage=%s mem=%s/%s/%s temp=%s maxTemp=%s "
            "fan=%s power=%s/%s core=%s/%s memFreq=%s/%s engines=%s"
            % (
                g.get("name"), g.get("vendor"), g.get("driverVersion"), g.get("driverDate"),
                g.get("usagePercent"), g.get("memoryUsed"), g.get("sharedUsed"), g.get("memoryTotal"),
                g.get("temperatureC"), g.get("maxTemperatureC"), g.get("fanPercent"), g.get("powerW"),
                g.get("powerLimitW"), g.get("coreFreqMhz"), g.get("maxCoreFreqMhz"),
                g.get("memFreqMhz"), g.get("maxMemFreqMhz"), len(g.get("engines") or []),
            )
        )
    for b in bats[:3]:
        print(
            "       battery name=%s pct=%s state=%s volt=%s full=%s design=%s cycles=%s temp=%s "
            "chem=%s mfr=%s serial=%s tte=%s ttf=%s"
            % (
                b.get("name"), b.get("percentage"), b.get("state"), b.get("voltageV"),
                b.get("fullChargeMah"), b.get("designMah"), b.get("cycleCount"), b.get("temperatureC"),
                b.get("chemistry"), b.get("manufacturer"), b.get("serial"),
                b.get("timeToEmptySec"), b.get("timeToFullSec"),
            )
        )
    if nets:
        n0 = nets[0]
        if n0.get("rxKbps") is None or n0.get("txKbps") is None:
            fail(f"nets[0] 速率缺失: {n0!r}")
        else:
            ok(f"nets n={len(nets)} first={n0.get('name')} rx={n0.get('rxKbps')} tx={n0.get('txKbps')}")
    else:
        fail("nets 为空")

    # ---------------- 平台专项 ----------------
    if args.platform == "windows":
        if (cpu.get("l1Kb") or 0) <= 0:
            fail(f"windows cpu.l1Kb 无效: {cpu.get('l1Kb')!r}")
        else:
            ok(f"windows cpu.l1Kb={cpu.get('l1Kb')} l2Kb={cpu.get('l2Kb')} l3Kb={cpu.get('l3Kb')}")
    if args.max_ms and ms > args.max_ms:
        fail(f"耗时 {ms} ms 超过上限 {args.max_ms} ms（疑似回归到外部命令慢采集）")
    elif args.max_ms:
        ok(f"耗时 {ms} ms <= {args.max_ms} ms")

    if failures:
        print("PERF_SNAPSHOT_SMOKE_FAILED failures=%d" % len(failures))
        sys.exit(1)
    print(f"PERF_SNAPSHOT_SMOKE_OK platform={args.platform} ms={ms}")


if __name__ == "__main__":
    main()
