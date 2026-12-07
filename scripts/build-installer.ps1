param([ValidateSet('nvidia', 'amd')][string]$Gpu = 'nvidia')
# Builds an installer for friends:  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-installer.ps1 [-Gpu amd]
# - nvidia (default): every GPU generation the translator supports (RTX 20/GTX 16 up to RTX 50), in a
#   build dir of its own so the dev build (sm_89 only) stays as it is.
# - amd: whisper.cpp on Vulkan + ONNX Runtime DirectML; no CUDA file in the installer.
# Writes "Tradutor Rob Run_<version>_x64-NVIDIA-setup.exe" or "...-AMD-setup.exe".

$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Set-Location $repo

if ($Gpu -eq 'amd') {
    . "$PSScriptRoot\rust-env.ps1" -Amd
    # Short path, as in rust-env.ps1 -Amd: MSBuild's FileTracker fails past 260 characters.
    $env:CARGO_TARGET_DIR = "$env:USERPROFILE\rvk-dist"
    $config = 'tauri.installer.amd.conf.json'
    $flavor = 'AMD'
} else {
    $env:CUDAARCHS = "75;86;89;120"
    . "$PSScriptRoot\rust-env.ps1"
    $env:CARGO_TARGET_DIR = "$env:USERPROFILE\.tts-robrun\target-dist"
    $config = 'tauri.installer.conf.json'
    $flavor = 'NVIDIA'
}

# What goes next to the exe: cudart (NVIDIA only, loaded at start), espeak and the license notices.
$data = "$env:USERPROFILE\.tts-robrun\rust-data"
$extra = "$repo\app\src-tauri\bundle-extra"
if (Test-Path $extra) { Remove-Item -Recurse -Force $extra }
New-Item -ItemType Directory $extra | Out-Null
if ($Gpu -eq 'nvidia') { Copy-Item "$data\boot\cudart64_12.dll" $extra }
Copy-Item -Recurse "$data\espeak" "$extra\espeak"
Copy-Item -Recurse "$repo\app\src-tauri\licenses" "$extra\licenses"

$bundle = "$env:CARGO_TARGET_DIR\release\bundle\nsis"
if (Test-Path $bundle) { Get-ChildItem "$bundle\*-setup.exe" | Remove-Item -Force }

Push-Location "$repo\app\src-tauri"
try {
    # The bundle settings live apart: tauri-build would demand bundle-extra in every dev build.
    # Arguments after "--" go to cargo build: the AMD flavor swaps the default feature.
    $cargoArgs = @(($env:RRT_CARGO_FLAGS -split ' ') | Where-Object { $_ })
    if ($cargoArgs.Count -gt 0) {
        cargo tauri build --bundles nsis --config $config -- @cargoArgs
    } else {
        cargo tauri build --bundles nsis --config $config
    }
    if ($LASTEXITCODE -ne 0) { throw "cargo tauri build failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

$setup = Get-ChildItem "$bundle\*-setup.exe" | Sort-Object LastWriteTime | Select-Object -Last 1
$named = $setup.Name -replace '-setup\.exe$', "-$flavor-setup.exe"
Move-Item -Force $setup.FullName "$bundle\$named"
$setup = Get-Item "$bundle\$named"
"Installer: $($setup.FullName)"
"Size: {0:N1} MB" -f ($setup.Length / 1MB)
