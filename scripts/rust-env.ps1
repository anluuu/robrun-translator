# Dot-source before any cargo command:  . .\scripts\rust-env.ps1
# Sets up the Rust/CUDA build environment and points the app at the dev data dir.

$cuda = "C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.9"
$extra = @(
    "$env:USERPROFILE\.cargo\bin",
    "C:\Program Files\CMake\bin",
    "$cuda\bin"
)
foreach ($p in $extra) {
    if (($env:PATH -split ';') -notcontains $p) { $env:PATH = "$p;$env:PATH" }
}

$env:CUDA_PATH = $cuda
$env:CUDA_PATH_V12_9 = $cuda
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
# Dev builds target only the RTX 40 series (sm_89); release builds use "75;86;89;120".
if (-not $env:CUDAARCHS) { $env:CUDAARCHS = "89" }
# Build output outside OneDrive: it is several GB and would be synced otherwise.
$env:CARGO_TARGET_DIR = "$env:USERPROFILE\.tts-robrun\target"
# The app normally uses %LOCALAPPDATA%\RobRunTranslator; in dev we use this folder.
$env:RRT_DATA_DIR = "$env:USERPROFILE\.tts-robrun\rust-data"
# cudart64_12.dll must be loadable at process start (the installer will put it next to the exe).
$boot = "$env:RRT_DATA_DIR\boot"
if (($env:PATH -split ';') -notcontains $boot) { $env:PATH = "$boot;$env:PATH" }
