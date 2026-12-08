// Delay-loaded GPU DLLs: the exe starts without them, and they load on first use, after the
// first-run screens have checked the PC (and, for CUDA, after runtime::prepare_runtime()).
// - NVIDIA flavor: whisper.cpp links the CUDA runtime at load time. cudart64_12.dll is needed before
//   main() (nvcc's static constructors register the kernels), so it must sit next to the exe (dev: on
//   PATH via scripts/rust-env.ps1). cuBLAS (hundreds of MB, downloaded at first run) is delay-loaded
//   from the data dir.
// - AMD flavor: whisper.cpp links vulkan-1.dll, which the GPU driver installs. Delay-loading it lets a
//   PC without Vulkan open the app and read "atualize o driver" instead of a Windows load error.
fn main() {
    let dll = if std::env::var_os("CARGO_FEATURE_NVIDIA").is_some() {
        "cublas64_12.dll"
    } else if std::env::var_os("CARGO_FEATURE_AMD").is_some() {
        "vulkan-1.dll"
    } else {
        return;
    };
    println!("cargo:rustc-link-arg=/DELAYLOAD:{dll}");
    println!("cargo:rustc-link-lib=delayimp");
    // LNK4199: binaries that never call whisper (e.g. an empty test harness) have no import from it.
    println!("cargo:rustc-link-arg=/IGNORE:4199");
}
