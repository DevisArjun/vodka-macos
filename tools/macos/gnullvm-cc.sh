#!/bin/sh
# C driver and linker for x86_64-pc-windows-gnullvm on macOS (docs/macos.md).
# That target keeps Rust's thread-locals in static TLS as the MSVC target
# does, which the loader relies on. Homebrew has no llvm-mingw, so this
# drives Homebrew clang and lld against the Homebrew mingw-w64 runtime:
# MinGW's libgcc_eh stands in for LLVM's libunwind (both export the same
# _Unwind_* functions), and the C++ runtime D3D12 Memory Allocator needs is
# MinGW's libstdc++, linked statically so vodka.exe needs no DLL of it.
set -eu
M="${MINGW_PREFIX:-/opt/homebrew/opt/mingw-w64/toolchain-x86_64}"
version="$("$M/bin/x86_64-w64-mingw32-gcc" -dumpfullversion)"
GCC_LIB="$M/lib/gcc/x86_64-w64-mingw32/$version"
LLVM="${LLVM_PREFIX:-/opt/homebrew/opt/llvm}"
LLD="${LLD_PREFIX:-/opt/homebrew/opt/lld}"
LIB="$M/x86_64-w64-mingw32/lib"
for a in "$@"; do
    case "$a" in
        -lunwind) set -- "$@" -lgcc_eh -lgcc ;;
        -lstdc++|-lc++) set -- "$@" "$LIB/libstdc++.a" "$LIB/libwinpthread.a" -lgcc_eh -lgcc ;;
        *) set -- "$@" "$a" ;;
    esac
    shift
done
exec "$LLVM/bin/clang" --target=x86_64-w64-windows-gnu -Qunused-arguments \
    --sysroot="$M/x86_64-w64-mingw32" -fuse-ld="$LLD/bin/ld.lld" \
    -L"$GCC_LIB" -L"$LIB" "$@"
