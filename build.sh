#!/usr/bin/env bash
# 构建 CodecRouter（Rust / GNU 工具链）。
# 前置：rust-toolchain.toml 固定 stable-x86_64-pc-windows-gnu；链接器在 .tools/mingw64/bin。
set -euo pipefail
cd "$(dirname "$0")"

export PATH="$HOME/.cargo/bin:$PWD/.tools/mingw64/bin:$PATH"

cargo build --release --workspace

mkdir -p release/Thumb
cp target/release/CodecRouterPlayer.exe release/
cp target/release/codecrouter.exe release/
cp target/release/CodecRouterThumb.dll release/Thumb/

echo "构建完成：release/（CodecRouterPlayer.exe / codecrouter.exe / Thumb/CodecRouterThumb.dll）"
