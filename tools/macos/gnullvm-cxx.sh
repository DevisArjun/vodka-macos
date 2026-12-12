#!/bin/sh
# C++ compiler for x86_64-pc-windows-gnullvm on macOS (docs/macos.md):
# Homebrew clang++ with the Homebrew mingw-w64 headers and MinGW's libstdc++
# (clang's driver does not find that layout's C++ headers by itself). Only
# D3D12 Memory Allocator (`crates/larp-gpu/d3d12ma`) is C++.
set -eu
M="${MINGW_PREFIX:-/opt/homebrew/opt/mingw-w64/toolchain-x86_64}"
LLVM="${LLVM_PREFIX:-/opt/homebrew/opt/llvm}"
version="$("$M/bin/x86_64-w64-mingw32-gcc" -dumpfullversion)"
CXXINC="$M/x86_64-w64-mingw32/include/c++/$version"
exec "$LLVM/bin/clang++" --target=x86_64-w64-windows-gnu -Qunused-arguments \
    --sysroot="$M/x86_64-w64-mingw32" -nostdinc++ \
    -isystem "$CXXINC" -isystem "$CXXINC/x86_64-w64-mingw32" -isystem "$CXXINC/backward" "$@"
