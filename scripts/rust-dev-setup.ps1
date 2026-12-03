# Fills the dev data dir ($env:RRT_DATA_DIR) from the existing Python install.
# Safe to re-run: only copies what is missing or older. Run after . .\scripts\rust-env.ps1
$ErrorActionPreference = "Stop"

if (-not $env:RRT_DATA_DIR) { throw "Run . .\scripts\rust-env.ps1 first" }
$data = $env:RRT_DATA_DIR
$base = "$env:USERPROFILE\.tts-robrun"
$site = "$base\venv\Lib\site-packages"
$cudaBin = "C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.9\bin"
$repo = Split-Path -Parent $PSScriptRoot

function Copy-IfNewer([string]$src, [string]$dstDir) {
    if (-not (Test-Path $src)) { throw "Missing source: $src" }
    New-Item -ItemType Directory -Force $dstDir | Out-Null
    $dst = Join-Path $dstDir (Split-Path -Leaf $src)
    if (-not (Test-Path $dst) -or (Get-Item $src).LastWriteTime -gt (Get-Item $dst).LastWriteTime) {
        Copy-Item $src $dst -Force
    }
}

# Models
Copy-IfNewer "$base\modelos\whisper-ggml\ggml-medium-q8_0.bin" "$data\models\whisper"
Copy-IfNewer "$base\modelos\kokoro\kokoro-v1.0.onnx" "$data\models\kokoro"
Copy-IfNewer "$base\modelos\kokoro\voices-v1.0.bin" "$data\models\kokoro"
Copy-IfNewer "$base\spike-rust\vocab.json" "$data\models\kokoro"

# Runtime DLLs: ONNX Runtime + NVIDIA pip wheels, then the CUDA 12.9 toolkit ones on top
Get-ChildItem "$site\onnxruntime\capi\*.dll" | ForEach-Object { Copy-IfNewer $_.FullName "$data\runtime" }
Get-ChildItem "$site\nvidia\*\bin\*.dll" | ForEach-Object { Copy-IfNewer $_.FullName "$data\runtime" }
foreach ($dll in "cudart64_12.dll", "cublas64_12.dll", "cublasLt64_12.dll") {
    Copy-Item "$cudaBin\$dll" "$data\runtime\$dll" -Force
}
# cudart is needed before main() runs, so it goes next to the exe (dev: boot\ is on PATH).
New-Item -ItemType Directory -Force "$data\boot" | Out-Null
Copy-Item "$cudaBin\cudart64_12.dll" "$data\boot\cudart64_12.dll" -Force

# espeak-ng
Copy-IfNewer "$site\espeakng_loader\espeak-ng.dll" "$data\espeak"
if (-not (Test-Path "$data\espeak\espeak-ng-data\phontab")) {
    Copy-Item "$site\espeakng_loader\espeak-ng-data" "$data\espeak\espeak-ng-data" -Recurse -Force
}

# Glossary and settings (written once; the user may edit them afterwards)
if (-not (Test-Path "$data\glossary.toml")) { Copy-Item "$repo\glossario.toml" "$data\glossary.toml" }
if (-not (Test-Path "$data\settings.toml")) {
    "mic = `"fifine`"`r`ncable = `"CABLE Input`"`r`nheadset = `"HyperX`"`r`n" | Set-Content -Encoding utf8 "$data\settings.toml"
}

# Silero VAD for whisper.cpp (the only download, under 1 MB)
$vad = "$data\models\whisper\ggml-silero-v5.1.2.bin"
if (-not (Test-Path $vad)) {
    curl.exe -L --fail -s -o $vad "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin"
    if ($LASTEXITCODE -ne 0) { Remove-Item $vad -ErrorAction SilentlyContinue; throw "VAD download failed" }
}

foreach ($f in "runtime\onnxruntime.dll", "runtime\cudnn64_9.dll", "runtime\cublas64_12.dll", "models\whisper\ggml-silero-v5.1.2.bin") {
    if (-not (Test-Path "$data\$f")) { throw "Missing after setup: $f" }
}
Write-Output "rust-data pronto"
