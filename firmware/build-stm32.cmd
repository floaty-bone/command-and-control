@echo off
rem Builds the firmware for the STM32: c2-fc.elf/.bin/.hex for the board (NUCLEO-G474RE unless one is named),
rem then the test suites for a Cortex-M4F and runs them under QEMU. Usage: build-stm32.cmd [board]
rem The GNU Arm toolchain and QEMU come from firmware\.tools (see stm32\README.md), else the PATH.
rem CMake and Ninja come from Visual Studio's Build Tools.
setlocal
set "BOARD=%~1"
if "%BOARD%"=="" set "BOARD=nucleo-g474re"
cd /d "%~dp0"
for /d %%d in ("%~dp0.tools\gcc\*") do set "PATH=%%d\bin;%PATH%"
for /d %%d in ("%~dp0.tools\qemu\*") do set "PATH=%%d\bin;%PATH%"
set "PATH=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer;%PATH%"
for /f "usebackq delims=" %%i in (`vswhere.exe -latest -products * -property installationPath`) do set "VS=%%i"
set "PATH=%VS%\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin;%VS%\Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja;%PATH%"

echo == %BOARD%
cmake -S . -B build\%BOARD% -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_TOOLCHAIN_FILE=stm32/arm-none-eabi.cmake -DC2_BOARD=%BOARD% || exit /b 1
cmake --build build\%BOARD% || exit /b 1
python tools\stack.py build\%BOARD%

echo == tests on a Cortex-M4F, under QEMU
cmake -S . -B build\qemu-mps2-an386 -G Ninja -DCMAKE_BUILD_TYPE=Release -DCMAKE_TOOLCHAIN_FILE=stm32/arm-none-eabi.cmake -DC2_BOARD=qemu-mps2-an386 || exit /b 1
cmake --build build\qemu-mps2-an386 || exit /b 1
ctest --test-dir build\qemu-mps2-an386 --output-on-failure
