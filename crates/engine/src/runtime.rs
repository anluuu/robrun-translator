//! Makes the GPU runtime DLLs (CUDA, cuDNN, ONNX Runtime) in the data dir loadable.
//!
//! The CUDA DLLs used by whisper.cpp are delay-loaded (see build.rs), so this must run before
//! the first whisper or ONNX Runtime call.

use std::path::Path;

use windows::Win32::System::LibraryLoader::{AddDllDirectory, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, SetDefaultDllDirectories};
use windows::core::HSTRING;

use crate::EngineError;

/// cudart64_12.dll is not here: it sits next to the exe (needed before main() runs).
const REQUIRED: &[&str] = &["onnxruntime.dll", "cublas64_12.dll", "cudnn64_9.dll"];

pub fn prepare_runtime(dir: &Path) -> Result<(), EngineError> {
    for file in REQUIRED {
        if !dir.join(file).is_file() {
            return Err(EngineError::Runtime(format!("falta {file} em {}", dir.display())));
        }
    }
    unsafe {
        SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)
            .map_err(|e| EngineError::Runtime(format!("SetDefaultDllDirectories: {e}")))?;
        if AddDllDirectory(&HSTRING::from(dir.as_os_str())).is_null() {
            return Err(EngineError::Runtime(format!("não consegui usar a pasta {}", dir.display())));
        }
    }
    // ONNX Runtime's CUDA provider resolves cuDNN/cuBLAS through PATH as well.
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut joined = dir.as_os_str().to_owned();
    joined.push(";");
    joined.push(&path);
    // SAFETY: called once at startup, before worker threads read the environment.
    unsafe { std::env::set_var("PATH", joined) };
    Ok(())
}
