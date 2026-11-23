# Building

The client is [Horizon NX](https://github.com/KoHaku743/horizon-nx) (branch `switch-v010`, commit `329edd6248f4246b1b0d6e8afea74c189907ad20`) and [bevy-horizon](https://github.com/JohnUzoka/bevy-horizon) (commit `3eac779b232ee47cd0eb957676c64386ac7b0f1d`) with the changes in `patches/` applied.

## What you need
- Windows with [rustup](https://rustup.rs) and the nightly toolchain named in `build/build-nx2.ps1`
- devkitPro with devkitA64, and the Switch 2 libraries (libounce and OunceVK) from the [ounce-devkit](https://github.com/ouncebrew/ounce-devkit) installed under `DEVKITPRO`
- Git

## The client
```powershell
git clone https://github.com/KoHaku743/horizon-nx
git -C horizon-nx checkout 329edd6248f4246b1b0d6e8afea74c189907ad20
git -C horizon-nx apply --ignore-whitespace ..\patches\horizon-nx.patch
git clone https://github.com/JohnUzoka/bevy-horizon
git -C bevy-horizon checkout 3eac779b232ee47cd0eb957676c64386ac7b0f1d
git -C bevy-horizon apply --ignore-whitespace ..\patches\bevy-horizon.patch
.\build\build-nx2.ps1 -HorizonNx .\horizon-nx -BevyHorizon .\bevy-horizon
```
The result is an ELF in `horizon-nx\target\aarch64-nintendo-horizon\release\`. Turn it into `horizon.nro` with `elf2nro` from devkitPro, as `packaging/switch` in Horizon NX does.

The Microsoft sign-in uses an Azure application. `build-nx2.ps1` takes it as `-MsaClientId`; register your own for a build you distribute.

## The setup program
`setup/` is a Rust project. It carries `horizon.nro`, Horizon's `horizon-prepare` tool and the tools' data inside itself:
1. Build `horizon-prepare` from Horizon NX with the C runtime linked in, so the program runs on a Windows without the Visual C++ redistributable: `RUSTFLAGS="-C target-feature=+crt-static" cargo build --release -p horizon-prepare`.
2. Run `python build\make_payload.py <horizon.nro> <horizon-prepare.exe> <folder>`. The folder holds `research-lock.json`, `exporters/` (made by `horizon-prepare compile-exporters`), and `crates/` and `mods/` from Horizon NX.
3. `cargo build --release` in `setup/`. The result is `setup\target\release\horizon-nx2-setup.exe`.
