@echo off
rem The program that is packed: for any processor with AVX2, without this PC's folder names in it.
setlocal
set RUSTFLAGS=-C target-cpu=x86-64-v3 --remap-path-prefix=%CD%=heatwave --remap-path-prefix=%USERPROFILE%\.cargo=cargo --remap-path-prefix=%USERPROFILE%\.rustup=rustup
cargo build --locked --profile play --target x86_64-pc-windows-msvc -p larp %*
