# Fetches the GNU Arm toolchain and QEMU (xPack builds) into firmware\.tools, for build-stm32.cmd. Nothing is
# installed system-wide; delete the folder to remove them.
$ErrorActionPreference = 'Stop'
$tools = Join-Path $PSScriptRoot '..\.tools'
$get = @(
  @{ Name = 'gcc';  Url = 'https://github.com/xpack-dev-tools/arm-none-eabi-gcc-xpack/releases/download/v14.2.1-1.1/xpack-arm-none-eabi-gcc-14.2.1-1.1-win32-x64.zip' },
  @{ Name = 'qemu'; Url = 'https://github.com/xpack-dev-tools/qemu-arm-xpack/releases/download/v8.2.6-1/xpack-qemu-arm-8.2.6-1-win32-x64.zip' }
)
foreach ($t in $get) {
  $dir = Join-Path $tools $t.Name
  if (Test-Path $dir) { Write-Host "$($t.Name): already in $dir"; continue }
  $zip = Join-Path $tools "$($t.Name).zip"
  New-Item -ItemType Directory -Force $tools | Out-Null
  Write-Host "$($t.Name): downloading"
  Invoke-WebRequest -Uri $t.Url -OutFile $zip
  Expand-Archive -Path $zip -DestinationPath $dir
  Remove-Item $zip
}
Write-Host 'done'
