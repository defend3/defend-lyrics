#!/bin/sh
# Builds the Windows exe on Linux with mingw-w64. On Windows, "cargo build --release" is enough.
export RUSTC_BOOTSTRAP=1 CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
exec cargo build --release -Zbuild-std=std,panic_abort --target x86_64-pc-windows-gnu "$@"
