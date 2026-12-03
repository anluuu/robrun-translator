// whisper.cpp links the CUDA runtime at load time.
// - cudart64_12.dll is needed before main() (nvcc's static constructors register the kernels),
//   so it must sit next to the exe (dev: on PATH via scripts/rust-env.ps1).
// - cuBLAS (hundreds of MB, downloaded at first run) is only called later, so it is
//   delay-loaded from the data dir after runtime::prepare_runtime().
fn main() {
    println!("cargo:rustc-link-arg=/DELAYLOAD:cublas64_12.dll");
    println!("cargo:rustc-link-lib=delayimp");
    // LNK4199: binaries that never call whisper (e.g. an empty test harness) have no cuBLAS import.
    println!("cargo:rustc-link-arg=/IGNORE:4199");
}
