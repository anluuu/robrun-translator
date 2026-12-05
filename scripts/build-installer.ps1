# Builds the installer for friends:  powershell -NoProfile -ExecutionPolicy Bypass -File scripts\build-installer.ps1
# Every GPU generation the translator supports (RTX 20/GTX 16 up to RTX 50), in a build dir of its own
# so the dev build (sm_89 only) stays as it is.

$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot -Parent
Set-Location $repo

$env:CUDAARCHS = "75;86;89;120"
. "$PSScriptRoot\rust-env.ps1"
$env:CARGO_TARGET_DIR = "$env:USERPROFILE\.tts-robrun\target-dist"

# What goes next to the exe: cudart (loaded at start), espeak and the license notices.
$data = "$env:USERPROFILE\.tts-robrun\rust-data"
$extra = "$repo\app\src-tauri\bundle-extra"
if (Test-Path $extra) { Remove-Item -Recurse -Force $extra }
New-Item -ItemType Directory $extra | Out-Null
Copy-Item "$data\boot\cudart64_12.dll" $extra
Copy-Item -Recurse "$data\espeak" "$extra\espeak"
Copy-Item -Recurse "$repo\app\src-tauri\licenses" "$extra\licenses"

Push-Location "$repo\app\src-tauri"
try {
    # The bundle settings live apart: tauri-build would demand bundle-extra in every dev build.
    cargo tauri build --bundles nsis --config tauri.installer.conf.json
    if ($LASTEXITCODE -ne 0) { throw "cargo tauri build failed ($LASTEXITCODE)" }
} finally {
    Pop-Location
}

$setup = Get-ChildItem "$env:CARGO_TARGET_DIR\release\bundle\nsis\*-setup.exe" | Sort-Object LastWriteTime | Select-Object -Last 1
"Installer: $($setup.FullName)"
"Size: {0:N1} MB" -f ($setup.Length / 1MB)
