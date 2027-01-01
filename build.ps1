# 构建 CodecRouter（Rust / GNU 工具链）。
# 前置：rust-toolchain.toml 固定 stable-x86_64-pc-windows-gnu；链接器在 .tools\mingw64\bin。
$ErrorActionPreference = 'Stop'
Set-Location -Path $PSScriptRoot

$env:PATH = "$env:USERPROFILE\.cargo\bin;$PSScriptRoot\.tools\mingw64\bin;$env:PATH"

cargo build --release --workspace
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force -Path "$PSScriptRoot\release\Thumb" | Out-Null
Copy-Item -Force "$PSScriptRoot\target\release\CodecRouterPlayer.exe" "$PSScriptRoot\release\"
Copy-Item -Force "$PSScriptRoot\target\release\codecrouter.exe" "$PSScriptRoot\release\"
Copy-Item -Force "$PSScriptRoot\target\release\CodecRouterThumb.dll" "$PSScriptRoot\release\Thumb\"

Write-Host "构建完成：release/（CodecRouterPlayer.exe / codecrouter.exe / Thumb/CodecRouterThumb.dll）"
