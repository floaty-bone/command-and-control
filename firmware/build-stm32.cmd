@echo off
rem Builds the firmware for an STM32: one vehicle (a folder in vehicles\, quadcopter unless named) on one board (a
rem folder in boards\, stm32h743vit unless named), as c2-fc.elf/.bin/.hex in build\<vehicle>-<board>. Then builds
rem the test suites for a Cortex-M4F and runs them under QEMU, and times the route monitors on the H743's Cortex-M7
rem under QEMU (the board's own flags, counting instructions).  Usage: build-stm32.cmd [vehicle] [board]
rem The GNU Arm toolchain and QEMU come from firmware\.tools (see boards\README.md), else the PATH.
rem CMake and Ninja come from Visual Studio's Build Tools.
setlocal
set "VEHICLE=%~1"
if "%VEHICLE%"=="" set "VEHICLE=quadcopter"
set "BOARD=%~2"
if "%BOARD%"=="" set "BOARD=stm32h743vit"
cd /d "%~dp0"
for /d %%d in ("%~dp0.tools\gcc\*") do set "PATH=%%d\bin;%PATH%"
for /d %%d in ("%~dp0.tools\qemu\*") do set "PATH=%%d\bin;%PATH%"
set "PATH=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer;%PATH%"
for /f "usebackq delims=" %%i in (`vswhere.exe -latest -products * -property installationPath`) do set "VS=%%i"
set "PATH=%VS%\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin;%VS%\Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja;%PATH%"
set "TOOLCHAIN=-DCMAKE_TOOLCHAIN_FILE=boards/bare-metal/arm-none-eabi.cmake"

echo == %VEHICLE% on %BOARD%
cmake --no-warn-unused-cli -S . -B build\%VEHICLE%-%BOARD% -G Ninja -DCMAKE_BUILD_TYPE=Release %TOOLCHAIN% -DC2_VEHICLE=%VEHICLE% -DC2_BOARD=%BOARD% || exit /b 1
cmake --build build\%VEHICLE%-%BOARD% || exit /b 1
python tools\stack.py build\%VEHICLE%-%BOARD%

echo == tests on a Cortex-M4F, under QEMU
cmake --no-warn-unused-cli -S . -B build\qemu-m4f -G Ninja -DCMAKE_BUILD_TYPE=Release %TOOLCHAIN% -DC2_VEHICLE=%VEHICLE% -DC2_BOARD=qemu-m4f || exit /b 1
cmake --build build\qemu-m4f || exit /b 1
ctest --test-dir build\qemu-m4f --output-on-failure || exit /b 1

echo == the monitors' worst-case time on the H743's Cortex-M7, under QEMU
cmake --no-warn-unused-cli -S . -B build\qemu-m7 -G Ninja -DCMAKE_BUILD_TYPE=Release %TOOLCHAIN% -DC2_VEHICLE=%VEHICLE% -DC2_BOARD=qemu-m7 || exit /b 1
cmake --build build\qemu-m7 || exit /b 1
ctest --test-dir build\qemu-m7 --output-on-failure -V -R monitor-time | findstr /c:"monitors," /c:"instructions" /c:"Passed" /c:"Failed"
ctest --test-dir build\qemu-m7 --output-on-failure
