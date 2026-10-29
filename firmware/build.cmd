@echo off
rem Builds the firmware for this PC and runs its tests. MSVC comes from Visual Studio's Build Tools.
setlocal
rem vcvars64 looks for vswhere on the PATH itself.
set "PATH=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer;%PATH%"
for /f "usebackq delims=" %%i in (`vswhere.exe -latest -products * -property installationPath`) do set "VS=%%i"
call "%VS%\VC\Auxiliary\Build\vcvars64.bat" >nul || exit /b 1
cd /d "%~dp0"
if not exist build\host\build.ninja cmake -S . -B build\host -G Ninja -DCMAKE_BUILD_TYPE=Debug || exit /b 1
cmake --build build\host || exit /b 1
ctest --test-dir build\host --output-on-failure
