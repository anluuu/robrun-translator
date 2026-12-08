param([switch]$Amd)
# Dot-source before any cargo command:  . .\scripts\rust-env.ps1   (AMD flavor: . .\scripts\rust-env.ps1 -Amd)
# Sets up the Rust build environment and points the app at the dev data dir.
# Pass $env:RRT_CARGO_FLAGS to cargo (split on spaces): empty for NVIDIA, the feature switch for AMD.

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

if ($Amd) {
    # whisper.cpp's Vulkan backend compiles its shaders with the SDK's glslc.
    $env:VULKAN_SDK = "C:\VulkanSDK\1.4.363.1"
    $vkBin = "$env:VULKAN_SDK\Bin"
    if (($env:PATH -split ';') -notcontains $vkBin) { $env:PATH = "$vkBin;$env:PATH" }
    # Short path: MSBuild's FileTracker fails past 260 characters (FTK1011) on the Vulkan shader build.
    $env:CARGO_TARGET_DIR = "$env:USERPROFILE\rvk"
    $env:RRT_DATA_DIR = "$env:USERPROFILE\.tts-robrun\amd-data"
    $env:RRT_CARGO_FLAGS = "--no-default-features --features amd"
    return
}

# Build output outside OneDrive: it is several GB and would be synced otherwise.
$env:CARGO_TARGET_DIR = "$env:USERPROFILE\.tts-robrun\target"
# The app normally uses %LOCALAPPDATA%\RobRunTranslator; in dev we use this folder.
$env:RRT_DATA_DIR = "$env:USERPROFILE\.tts-robrun\rust-data"
$env:RRT_CARGO_FLAGS = ""
# cudart64_12.dll must be loadable at process start (the installer will put it next to the exe).
$boot = "$env:RRT_DATA_DIR\boot"
if (($env:PATH -split ';') -notcontains $boot) { $env:PATH = "$boot;$env:PATH" }
