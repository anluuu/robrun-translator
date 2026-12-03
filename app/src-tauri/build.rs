// Same CUDA loading as crates/engine/build.rs (link args do not cross packages):
// cudart64_12.dll must sit next to rrt-app.exe (dev: on PATH via scripts/rust-env.ps1);
// cuBLAS is delay-loaded from the data dir after runtime::prepare_runtime().
fn main() {
    println!("cargo:rustc-link-arg=/DELAYLOAD:cublas64_12.dll");
    println!("cargo:rustc-link-lib=delayimp");
    println!("cargo:rustc-link-arg=/IGNORE:4199");
    tauri_build::build();
}
