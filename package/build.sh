#!/bin/bash
# Builds everything that is ours: bin/larp.exe, its replacement shaders, the launcher and the setup program.
# The same on a PC and on GitHub (.github/workflows/build.yml). Needs Rust, Visual Studio's C++ tools and the Windows SDK.
set -e
cd "$(dirname "$0")/.."
here=$(cygpath -w "$PWD"); home=$(cygpath -w "$USERPROFILE"); s=$'\x1f'
# Any processor with AVX2; laid out by how often its code runs in play (larp.profdata); no folder names of this PC in it.
flags="-Ctarget-cpu=x86-64-v3${s}-Cprofile-use=$(cygpath -m "$PWD/package/larp.profdata")"
flags="$flags${s}--remap-path-prefix=$here=heatwave${s}--remap-path-prefix=${CARGO_HOME:-$home\\.cargo}=cargo${s}--remap-path-prefix=${RUSTUP_HOME:-$home\\.rustup}=rustup"
CARGO_ENCODED_RUSTFLAGS="$flags" cargo build --locked --profile play --target x86_64-pc-windows-msvc -p larp "$@"
./launcher/build.cmd
./setup/build.cmd
ls -la target/x86_64-pc-windows-msvc/play/larp.exe launcher/Heatwave.exe setup/HeatwaveSetup.exe
