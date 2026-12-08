// Same delay-loading as crates/engine/build.rs (link args do not cross packages):
// NVIDIA: cudart64_12.dll sits next to rrt-app.exe (dev: on PATH via scripts/rust-env.ps1) and cuBLAS
// is delay-loaded from the data dir after runtime::prepare_runtime().
// AMD: vulkan-1.dll is delay-loaded, so a PC without Vulkan still reaches the first-run check.
fn main() {
    let dll = if std::env::var_os("CARGO_FEATURE_NVIDIA").is_some() {
        Some("cublas64_12.dll")
    } else if std::env::var_os("CARGO_FEATURE_AMD").is_some() {
        Some("vulkan-1.dll")
    } else {
        None
    };
    if let Some(dll) = dll {
        println!("cargo:rustc-link-arg=/DELAYLOAD:{dll}");
        println!("cargo:rustc-link-lib=delayimp");
        println!("cargo:rustc-link-arg=/IGNORE:4199");
    }
    tauri_build::build();
}
