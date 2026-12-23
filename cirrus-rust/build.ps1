# Cirrus (Rust + gpui-kit 1.1) — one-shot build script
#
# Usage:
#   .\build.ps1           # release build, stage single exe to out\release
#   .\build.ps1 -Debug    # dev build, stage to out\debug
#   .\build.ps1 -Run      # launch right after building
#
# This is a pure Rust build: no CMake, no C ABI, no core-ui.dll to locate.

[CmdletBinding()]
param(
    [switch]$Debug,
    [switch]$Run
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Definition
Set-Location $root

function Write-Step($text) { Write-Host "==> $text" -ForegroundColor Cyan }

# ---------------------------------------------------------------- toolchain
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    if (Test-Path "$env:USERPROFILE\.cargo\bin\cargo.exe") {
        $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    } else {
        throw "未找到 cargo。请先安装 Rust 工具链（https://rustup.rs），或把 %USERPROFILE%\.cargo\bin 加进 PATH。"
    }
}
Write-Step "cargo $((cargo --version) -join ' ')"

# ------------------------------------------------------------------- build
$cargoArgs = @('build', '-p', 'cirrus-ui')
if (-not $Debug) { $cargoArgs += '--release' }

Write-Step "cargo $($cargoArgs -join ' ')"
& cargo @cargoArgs
if ($LASTEXITCODE -ne 0) { throw "cargo build 失败（exit $LASTEXITCODE）" }

# --------------------------------------------------------------- lay out out\
$targetDir = if ($Debug) { 'debug' } else { 'release' }
$staging = Join-Path $root "out\$targetDir"
if (Test-Path $staging) { Remove-Item $staging -Recurse -Force }
New-Item -ItemType Directory -Path $staging -Force | Out-Null

$exe = Join-Path $root "target\$targetDir\cirrus_gpui_kit.exe"
if (-not (Test-Path $exe)) { throw "构建产物不存在：$exe" }
Copy-Item $exe $staging -Force
Write-Step "输出目录：$staging（单 exe，无外部 DLL / ui 目录）"

if ($Run) {
    Write-Step "启动 cirrus_gpui_kit"
    Start-Process (Join-Path $staging 'cirrus_gpui_kit.exe') -WorkingDirectory $staging
}
