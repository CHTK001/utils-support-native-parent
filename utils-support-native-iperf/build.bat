@echo off
REM
REM 构建 iPerf C 桥（chuaiperf + libiperf 3.x，MSVC），输出到
REM src\main\resources\native\iperf\win32-x86_64\chuaiperf.dll
REM
REM   build.bat                      # 自动获取 iperf 3.16 源码后构建
REM   build.bat --iperf C:\src       # 使用已有 iperf 源码 checkout
REM   build.bat --clean              # 删除已放入 native\ 的产物
REM   build.bat --offline            # 不自动下载（必须 --iperf）
REM
setlocal enabledelayedexpansion
set NAME=chuaiperf
set "ROOT=%~dp0"
set "SRC=%ROOT%src\main\c\iperf"
set "RES=%ROOT%src\main\resources\native"
set IPERF_SRC=unknown
set OFFLINE=0
set CLEAN=0

:parseloop
if "%1"=="" goto :parsedone
if /i "%~1"=="--iperf" (
  set IPERF_SRC=%~2
  shift
  shift
) else if /i "%~1"=="--iperf=" (
  set IPERF_SRC=%~1
  set IPERF_SRC=!IPERF_SRC:--iperf=!
  shift
) else if /i "%~1"=="--clean" (
  set CLEAN=1
  shift
) else if /i "%~1"=="--offline" (
  set OFFLINE=1
  shift
) else if /i "%~1"=="-h" or /i "%~1"=="--help" (
  goto :usage
) else (
  echo 未知参数: %1
  goto :usage
)
goto :parseloop

:parsedone

if !CLEAN!==1 (
  echo 清除已生成的 native 产物
  for /F "usebackq delims=" %%d in (`dir /B /AD "%RES%\iperf\*" 2^>nul`) do (
    if exist "%%d\chuaiperf.dll" del "%%d\chuaiperf.dll"
    if exist "%%d\libchuaiperf.so" del "%%d\libchuaiperf.so"
    if exist "%%d\libchuaiperf.dylib" del "%%d\libchuaiperf.dylib"
  )
  echo 完成。
  goto :done
)

:usage
echo 发布: build.bat [选项]
echo   --iperf DIR   iperf 源码 checkout 目录（含 src\iperf_api.h）
echo   --clean       删除已放入 src\main\resources\native\<os>-<arch>\ 的产物
echo   --offline     不自动下载 iperf 源码（必须 --iperf）
echo   -h, --help    帮助
goto :done

REM ============================================================
REM 1. iperf 源码
REM ============================================================
if "!IPERF_SRC!"=="unknown" if !OFFLINE! equ 0 (
  set "WORKDIR=%TEMP%\chua-iperf-src"
  if not exist "!WORKDIR!" mkdir "!WORKDIR!"
  echo 正在下载 iperf 3.16 源码 ...
  set "URL=https://github.com/esnet/iperf/archive/refs/tags/3.16.tar.gz"
  REM 注意：URL 必须用 !URL!（延迟展开），%URL% 在 if 块解析期展开为空
  REM -f：HTTP 404/5xx 时 curl 直接失败退出（0x 退出码 22），
  REM 不把错误页当产物落盘（2026-12-08 事故：tag 不存在时 404 HTML 骗过了存在性检查）
  curl -fsSL --max-time 300 -o "!WORKDIR!\iperf.tgz" "!URL!" 2>nul
  if not exist "!WORKDIR!\iperf.tgz" (
    echo 下载失败，请用 --iperf C:\path\iperf 指定源码
    exit /b 1
  )
  tar -xzf "!WORKDIR!\iperf.tgz" -C "!WORKDIR!"
  set "IPERF_SRC=!WORKDIR!\iperf-3.16"
)

if "!IPERF_SRC!"=="unknown" (
  echo 未提供 --iperf 且未授权下载（--offline）。
  exit /b 1
)

if not exist "!IPERF_SRC!\src\iperf_api.h" (
  echo 不是 iperf 源码: 找不到 !IPERF_SRC!\src\iperf_api.h
  exit /b 1
)

REM ============================================================
REM 2. 平台与 MSVC
REM ============================================================
REM 输出路径与 IperfBridge 资源根 /native/iperf/<platformDir>/ 对齐（Windows 沿用 JNA 旧名 win32-x86-64）
set TARGET_DIR=%RES%\iperf\win32-x86-64
if not exist "%TARGET_DIR%" mkdir "%TARGET_DIR%"
set SHARED_OUT=%TARGET_DIR%\%NAME%.dll
echo 平台: windows x86_64
echo iperf 源码: !IPERF_SRC!

set VCINSTALLDIR=
for /f "tokens=2,* delims= " %%a in ('vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationpath 2^>nul') do (
  set VCINSTALLDIR=%%b
)
if not defined VCINSTALLDIR (
  set VCINSTALLDIR=C:\Program Files\Microsoft Visual Studio\2022\Community
)
for %%f in ("!VCINSTALLDIR!\VC\Tools\MSVC\*\bin\Hostx64\x64\cl.exe") do (
  if exist "%%f" set CL="%%f"
)
if not defined CL (
  set CL=cl.exe
)
echo cl: !CL!
if not exist !CL! (
  echo 无法定位 cl.exe，请在 Developer PowerShell 中手动执行:
  echo   cl /LD /I!IPERF_SRC!\src /Fe!SHARED_OUT! %SRC%\chuaiperf.c !IPERF_SRC!\src\*.c ws2_32.lib
  exit /b 1
)

set VCVARS=!VCINSTALLDIR!\VC\Auxiliary\Build\vcvarsall.bat
if not exist "!VCVARS!" (
  echo 找不到 vcvarsall.bat: !VCVARS!
  exit /b 1
)
REM call 必须在顶层语句执行：写在 if 块内的 call 会被批处理解析器
REM 吞掉后续语句（2026-12-08 CI 实证：块内 call 后脚本静默终止、exit 0）
if exist "!VCVARS!" set "NEED_VCVARS=1"
if "!NEED_VCVARS!"=="1" call "!VCVARS!" x64 >nul 2>&1
where cl >nul 2>&1 || (
  echo cl.exe 不在 PATH（vcvarsall 未生效）
  exit /b 1
)

REM if exist 不支持通配符，用 dir 判断源码 .c 是否齐全
dir /b "!IPERF_SRC!\src\*.c" >nul 2>nul || (
  echo iperf 源码缺少 .c 文件
  exit /b 1
)

set IPERF_CS=
for %%f in ("!IPERF_SRC!\src\*.c") do set IPERF_CS=!IPERF_CS! "%%f"

echo 开始编译 chuaiperf （MSVC cl.exe），输出: !SHARED_OUT!
cl.exe /LD /DNDEBUG /W4 /MT /I "!IPERF_SRC!\src" /Fe"!SHARED_OUT!" "%SRC%\chuaiperf.c" !IPERF_CS! ws2_32.lib user32.lib advapi32.lib 2>"%SRC%\compile.log" || (
  echo 编译失败，查看 %SRC%\compile.log
  type "%SRC%\compile.log"
  exit /b 1
)

if exist "!SHARED_OUT!" (
  echo 产物: !SHARED_OUT!
  dir /B "!SHARED_OUT!"
  goto :done
)

echo 未生成产物 chuaiperf.dll（查看 %SRC%\compile.log 中的 cl 输出）
exit /b 1

:done
echo 完成。已生成: %RES%\iperf\win32-x86_64\chuaiperf.dll