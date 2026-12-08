@echo off
REM
REM 构建 iPerf C 桥（chuaiperf + libiperf 3.x，MSVC），输出到
REM src\main\resources\native\windows-x86_64\chuaiperf.dll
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
  echo 正在下载 iperf 3.16.1 源码 ...
  set URL=https://github.com/esnet/iperf/archive/refs/tags/3.16.1.tar.gz
  curl -sSL --max-time 300 -o "!WORKDIR!\iperf.tgz" %URL% 2>nul
  if not exist "!WORKDIR!\iperf.tgz" (
    echo 下载失败，请用 --iperf C:\path\iperf 指定源码
    goto :done
  )
  tar -xzf "!WORKDIR!\iperf.tgz" -C "!WORKDIR!"
  set IPERF_SRC=!WORKDIR!\iperf-3.16.1
)

if "!IPERF_SRC!"=="unknown" (
  echo 未提供 --iperf 且未授权下载（--offline）。
  goto :done
)

if not exist "!IPERF_SRC!\src\iperf_api.h" (
  echo 不是 iperf 源码: 找不到 !IPERF_SRC!\src\iperf_api.h
  goto :done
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
  goto :done
)

set VCVARS=!VCINSTALLDIR!\VC\Auxiliary\Build\vcvarsall.bat
if exist !VCVARS! (
  call "!VCVARS!" x64 2>nul || echo 自动桥接环境模块失败
)

if not exist "!IPERF_SRC!\src\*.c" (
  echo iperf 源码缺少 .c 文件
  goto :done
)

set IPERF_CS=
for %%f in ("!IPERF_SRC!\src\*.c") do set IPERF_CS=!IPERF_CS! "%%f"

echo 开始编译 chuaiperf （MSVC cl.exe），输出: !SHARED_OUT!
cl.exe /LD /DNDEBUG /W4 /MT /I "!IPERF_SRC!\src" /Fe"!SHARED_OUT!" "%SRC%\chuaiperf.c" !IPERF_CS! ws2_32.lib user32.lib advapi32.lib 2>"%SRC%\compile.log" || (
  echo 编译失败，查看 %SRC%\compile.log
  type "%SRC%\compile.log"
  goto :done
)

if exist "!SHARED_OUT!" (
  echo 产物: !SHARED_OUT!
  dir /B "!SHARED_OUT!"
  goto :done
)

echo 未生成产物 chuaiperf.dll（查看 %SRC%\compile.log 中的 cl 输出）

:done
echo 完成。已生成: %RES%\windows-x86_64\chuaiperf.dll