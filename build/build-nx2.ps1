# Builds the Horizon NX2 client for the Switch 2 on Windows.
#
# Needs: Rust (rustup) with the nightly named below, devkitPro with devkitA64 and the Switch 2
# libraries (libounce, OunceVK) installed under $env:DEVKITPRO, and the two upstream checkouts with
# the patches in ../patches applied (see ../README.md).
#
#   .\build-nx2.ps1 -HorizonNx C:\src\horizon-nx -BevyHorizon C:\src\bevy-horizon
param(
    [Parameter(Mandatory = $true)][string]$HorizonNx,
    [Parameter(Mandatory = $true)][string]$BevyHorizon,
    [string]$DevkitPro = 'C:/devkitPro',
    [string]$Nightly = 'nightly-2026-10-04',
    # The Azure application used for the Microsoft sign-in. Register your own, or leave the
    # default of the upstream launcher's application.
    [string]$MsaClientId = '331e08f8-172d-43b9-835a-3108c2fcdbf3'
)
$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$DevkitPro\devkitA64\bin;$DevkitPro\tools\bin;$env:Path"
$env:DEVKITPRO = $DevkitPro
$env:HORIZON_SWITCH2 = '1'
$env:HORIZON_MSA_CLIENT_ID = $MsaClientId
Set-Location $HorizonNx
$config = @(
    '--config', "$BevyHorizon/.cargo/config.toml",
    '--config', 'packaging/switch/cargo-bevy-horizon.toml',
    '--config', 'packaging/switch/cargo-patch.toml'
)
cargo "+$Nightly" build --release @config `
    -Z build-std=core,alloc,std,panic_abort -Z json-target-spec `
    --target "$BevyHorizon/aarch64-nintendo-horizon.json" `
    -p horizon-game --bin horizon-client --no-default-features `
    --features "audio,controllers,horizon-extras,nx2-vulkan"
if ($LASTEXITCODE -ne 0) { throw 'build failed' }
Write-Host "Built: $HorizonNx/target/aarch64-nintendo-horizon/release/horizon-client (an ELF)."
Write-Host 'Turn it into horizon.nro with elf2nro (devkitPro), as packaging/switch does.'
