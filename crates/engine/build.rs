// NVIDIA flavor only: whisper.cpp links the CUDA runtime at load time.
// - cudart64_12.dll is needed before main() (nvcc's static constructors register the kernels),
//   so it must sit next to the exe (dev: on PATH via scripts/rust-env.ps1).
// - cuBLAS (hundreds of MB, downloaded at first run) is only called later, so it is
//   delay-loaded from the data dir after runtime::prepare_runtime().
// The AMD flavor (Vulkan) links vulkan-1.dll, which the GPU driver installs.
fn main() {
    if std::env::var_os("CARGO_FEATURE_NVIDIA").is_some() {
        println!("cargo:rustc-link-arg=/DELAYLOAD:cublas64_12.dll");
        println!("cargo:rustc-link-lib=delayimp");
        // LNK4199: binaries that never call whisper (e.g. an empty test harness) have no cuBLAS import.
        println!("cargo:rustc-link-arg=/IGNORE:4199");
    }
}
