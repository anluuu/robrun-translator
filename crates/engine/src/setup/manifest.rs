//! The files downloaded on first run (pinned versions and SHA-256) and how to tell they are installed.

use std::path::Path;

use crate::EngineError;

pub const GIB: u64 = 1 << 30;

#[derive(Debug, Clone, PartialEq)]
pub enum Unpack {
    /// The download is the file itself; `to` is relative to the data root.
    File { to: String },
    /// A zip (Python wheel): the entries of `dir` named in `only` (empty = every `.dll` there)
    /// are written flat into `to`.
    Zip { dir: String, only: Vec<String>, to: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    /// Shown to the player (PT-BR).
    pub label: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// Bytes on disk once installed.
    pub unpacked: u64,
    pub unpack: Unpack,
    /// Paths (relative to the data root) that exist once the item is installed.
    pub expect: Vec<String>,
}

const PYPI: &str = "https://files.pythonhosted.org/packages";
const CUDNN_DLLS: [&str; 10] = [
    "cudnn64_9.dll",
    "cudnn_adv64_9.dll",
    "cudnn_cnn64_9.dll",
    "cudnn_engines_precompiled64_9.dll",
    "cudnn_engines_runtime_compiled64_9.dll",
    "cudnn_engines_tensor_ir64_9.dll",
    "cudnn_ext64_9.dll",
    "cudnn_graph64_9.dll",
    "cudnn_heuristic64_9.dll",
    "cudnn_ops64_9.dll",
];

/// A model file downloaded as is.
fn file(id: &str, label: &str, url: &str, size: u64, sha256: &str, to: &str) -> Item {
    Item {
        id: id.into(),
        label: label.into(),
        url: url.into(),
        size,
        sha256: sha256.into(),
        unpacked: size,
        unpack: Unpack::File { to: to.into() },
        expect: vec![to.into()],
    }
}

/// DLLs taken from a wheel into `runtime/`. `only` empty = every DLL of `dir`; `expect` names them.
#[allow(clippy::too_many_arguments)]
fn wheel(id: &str, label: &str, path: &str, size: u64, sha256: &str, unpacked: u64, dir: &str, only: &[&str], expect: &[&str]) -> Item {
    Item {
        id: id.into(),
        label: label.into(),
        url: format!("{PYPI}/{path}"),
        size,
        sha256: sha256.into(),
        unpacked,
        unpack: Unpack::Zip { dir: dir.into(), only: only.iter().map(|s| s.to_string()).collect(), to: "runtime".into() },
        expect: expect.iter().map(|f| format!("runtime/{f}")).collect(),
    }
}

/// What the first run downloads, in download order. Versions are the ones the owner's PC runs.
pub fn items() -> Vec<Item> {
    const ORT: [&str; 3] = ["onnxruntime.dll", "onnxruntime_providers_cuda.dll", "onnxruntime_providers_shared.dll"];
    const CUBLAS: [&str; 2] = ["cublas64_12.dll", "cublasLt64_12.dll"];
    vec![
        file(
            "whisper",
            "modelo de fala (Whisper)",
            "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium-q8_0.bin",
            823_369_779,
            "42a1ffcbe4167d224232443396968db4d02d4e8e87e213d3ee2e03095dea6502",
            "models/whisper/ggml-medium-q8_0.bin",
        ),
        file(
            "vad",
            "detector de voz",
            "https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin",
            885_098,
            "29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf",
            "models/whisper/ggml-silero-v5.1.2.bin",
        ),
        file(
            "kokoro",
            "voz em inglês (Kokoro)",
            "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx",
            325_532_387,
            "7d5df8ecf7d4b1878015a32686053fd0eebe2bc377234608764cc0ef3636a6c5",
            "models/kokoro/kokoro-v1.0.onnx",
        ),
        file(
            "voices",
            "vozes da Kokoro",
            "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/voices-v1.0.bin",
            28_214_398,
            "bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d",
            "models/kokoro/voices-v1.0.bin",
        ),
        wheel(
            "onnxruntime",
            "ONNX Runtime",
            "48/9e/f95af15627c8b9f866f2e372e467a9f1e14e7ebec224ed4b8e71ce970c81/onnxruntime_gpu-1.22.0-cp312-cp312-win_amd64.whl",
            214_923_964,
            "89cfd71e1ba17a4668e8770e344f22cde64bfd70b2ad3d03b8a390d4414b5995",
            336_226_448,
            "onnxruntime/capi",
            &ORT,
            &ORT,
        ),
        wheel(
            "cudnn",
            "cuDNN (NVIDIA)",
            "3e/fe/ed733d2337cdde5af83f6520778c90d5fe6bd5e5cbca16e368e8392ae5f8/nvidia_cudnn_cu12-9.29.0.40-py3-none-win_amd64.whl",
            698_319_054,
            "69e3b98a4307d9981cdb9503e252a9c7d1d760ded838b5728db98b714ba97088",
            1_086_320_736,
            "nvidia/cudnn/bin",
            &[],
            &CUDNN_DLLS,
        ),
        wheel(
            "cublas",
            "cuBLAS (NVIDIA)",
            "20/e2/fc9a0e985249d873150276d5afb02e39a66817fedbf1a385724393e505ed/nvidia_cublas_cu12-12.9.2.10-py3-none-win_amd64.whl",
            553_162_896,
            "623f43027d40d44ceadf0043f002bd25cf353e8f13ce90b9a87057019f560661",
            771_191_808,
            "nvidia/cublas/bin",
            &CUBLAS,
            &CUBLAS,
        ),
        wheel(
            "cufft",
            "cuFFT (NVIDIA)",
            "20/ee/29955203338515b940bd4f60ffdbc073428f25ef9bfbce44c9a066aedc5c/nvidia_cufft_cu12-11.4.1.4-py3-none-win_amd64.whl",
            200_067_309,
            "8e5bfaac795e93f80611f807d42844e8e27e340e0cde270dcb6c65386d795b80",
            287_136_768,
            "nvidia/cufft/bin",
            &["cufft64_11.dll"],
            &["cufft64_11.dll"],
        ),
    ]
}

/// `installed.toml`: per item id, the size of each file written when it was unpacked.
type Record = std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>>;

fn record_path(root: &Path) -> std::path::PathBuf {
    root.join("installed.toml")
}

fn read_record(root: &Path) -> Record {
    std::fs::read_to_string(record_path(root)).ok().and_then(|text| toml::from_str(&text).ok()).unwrap_or_default()
}

/// Items not (or no longer) on disk. A model must have its exact size; an unpacked item needs
/// every expected file, with the size recorded when it was unpacked (if there is a record: the
/// dev data dir has none).
pub fn missing(root: &Path, items: &[Item]) -> Vec<Item> {
    let record = read_record(root);
    let size_of = |rel: &str| std::fs::metadata(root.join(rel)).ok().filter(|m| m.is_file()).map(|m| m.len());
    items
        .iter()
        .filter(|item| match &item.unpack {
            Unpack::File { to } => size_of(to) != Some(item.size),
            Unpack::Zip { .. } => item.expect.iter().any(|rel| match (size_of(rel), record.get(&item.id).and_then(|r| r.get(rel))) {
                (None, _) => true,
                (Some(len), Some(&want)) => len != want,
                (Some(_), None) => false,
            }),
        })
        .cloned()
        .collect()
}

/// Remembers what an item wrote (replacing what it wrote before). Written to a temporary file
/// and renamed, so a crash never leaves half a record.
pub fn record_installed(root: &Path, id: &str, files: &[(String, u64)]) -> Result<(), EngineError> {
    let mut record = read_record(root);
    record.insert(id.to_string(), files.iter().cloned().collect());
    let text = toml::to_string(&record).map_err(|e| EngineError::Runtime(format!("installed.toml: {e}")))?;
    let path = record_path(root);
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, &path))
        .map_err(|e| EngineError::Runtime(format!("não consegui gravar {}: {e}", path.display())))
}

/// Free space to ask for before downloading `missing`: everything unpacked, plus the largest
/// wheel (it stays on disk until it is unpacked), plus 1 GiB of slack.
pub fn required_free(missing: &[Item]) -> u64 {
    if missing.is_empty() {
        return 0;
    }
    let unpacked: u64 = missing.iter().map(|i| i.unpacked).sum();
    let largest_wheel = missing.iter().filter(|i| matches!(i.unpack, Unpack::Zip { .. })).map(|i| i.size).max().unwrap_or(0);
    unpacked + largest_wheel + GIB
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(root: &Path, rel: &str, len: u64) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let f = std::fs::File::create(p).unwrap();
        f.set_len(len).unwrap();
    }

    fn item(id: &str) -> Item {
        items().into_iter().find(|i| i.id == id).unwrap()
    }

    fn ids(list: &[Item]) -> Vec<&str> {
        list.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn items_are_the_pinned_ones() {
        let all = items();
        assert_eq!(ids(&all), ["whisper", "vad", "kokoro", "voices", "onnxruntime", "cudnn", "cublas", "cufft"]);
        for i in &all {
            assert_eq!(i.sha256.len(), 64, "{}", i.id);
            assert!(i.sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()), "{}", i.id);
            assert!(i.url.starts_with("https://"), "{}", i.id);
            assert!(!i.expect.is_empty() && i.unpacked >= i.size / 2, "{}", i.id);
        }
        assert_eq!(item("whisper").unpack, Unpack::File { to: "models/whisper/ggml-medium-q8_0.bin".into() });
        assert_eq!(item("cudnn").expect.len(), 10);
    }

    #[test]
    fn fresh_install_needs_about_6_gb() {
        let need = required_free(&items());
        assert!(need > 5 * GIB && need <= 6 * GIB, "{need}");
        assert_eq!(required_free(&[]), 0);
    }

    #[test]
    fn missing_lists_absent_and_wrong_size_files() {
        let d = tempfile::tempdir().unwrap();
        let (whisper, vad) = (item("whisper"), item("vad"));
        put(d.path(), &whisper.expect[0], whisper.size);
        put(d.path(), &vad.expect[0], vad.size - 1);
        let gone = missing(d.path(), &items());
        assert_eq!(ids(&gone), ["vad", "kokoro", "voices", "onnxruntime", "cudnn", "cublas", "cufft"]);
    }

    #[test]
    fn dev_data_without_record_counts_as_installed() {
        let d = tempfile::tempdir().unwrap();
        for i in items() {
            for rel in &i.expect {
                let len = if matches!(i.unpack, Unpack::File { .. }) { i.size } else { 7 };
                put(d.path(), rel, len);
            }
        }
        assert!(missing(d.path(), &items()).is_empty());
    }

    #[test]
    fn recorded_size_mismatch_is_missing() {
        let d = tempfile::tempdir().unwrap();
        let cufft = item("cufft");
        put(d.path(), "runtime/cufft64_11.dll", 9);
        record_installed(d.path(), "cufft", &[("runtime/cufft64_11.dll".into(), 10)]).unwrap();
        assert_eq!(ids(&missing(d.path(), std::slice::from_ref(&cufft))), ["cufft"]);
        record_installed(d.path(), "cufft", &[("runtime/cufft64_11.dll".into(), 9)]).unwrap();
        assert!(missing(d.path(), &[cufft]).is_empty());
    }
}
