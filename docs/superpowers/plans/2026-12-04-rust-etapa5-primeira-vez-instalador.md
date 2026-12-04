# Rust Stage 5 (First Run, Downloads, Installer) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A friend installs a small NSIS installer without admin rights. On first open the app checks the PC, downloads ~2.8 GB from official sources (resumable, SHA-256 checked), and walks through 5 screens ending in a headset-only test. After that it opens straight to the normal window and never touches the internet again.

**Architecture:**
- **Engine (`crates/engine/src/setup/`).** Pure, tested modules:
  - `manifest`: what to download and how to tell it is installed;
  - `download`: a resumable downloader with `Range` and SHA-256, tested against a local HTTP server;
  - `pc`: the NVIDIA check through `nvml.dll` and the free-disk check, with the verdict logic pure.
- **App.** Decides at `ui_ready` between starting the engine (today's path), the first run and a repair screen. The engine is no longer started on launch when files are missing. New `setup_*` commands drive the screens. A test mode makes T record with the app focused and play **only on the headset**.
- **Installer.** `cargo tauri build` makes the NSIS installer (currentUser). It carries the exe, `cudart64_12.dll`, espeak-ng with its license, and third-party notices. A release script builds it with all four CUDA architectures in a separate target dir.

**Tech Stack:** as in stage 4, plus `ureq` 3 (HTTP) and `sha2` 0.10 (both **only after the owner's OK**), the `zip` crate (already a dependency), `libloading` for `nvml.dll`, `windows` features `Win32_Storage_FileSystem` and `Win32_UI_Shell` (an existing crate, no download), Tauri CLI 2 + NSIS (**only after the owner's OK**).

**Spec:** `docs/superpowers/specs/2026-12-04-rust-etapa5-primeira-vez-instalador-design.md` (approved). Parent spec: `docs/superpowers/specs/2026-12-03-tradutor-rust-design.md` (§7 first run, §8 downloads, §9 targets, §10 distribution).

## Global Constraints

- **Language and editing:**
  - Code, identifiers, comments and commits in English; UI in PT-BR.
  - Edit source with Edit/Write, never Get-Content/Set-Content.
  - Line endings: `index.html`, `main.js`, `style.css` and `main.rs` are CRLF; `engine_host.rs` and new files are LF. sed patterns with `\r` or `$` can miss silently.
- **Downloads and installs need the owner's OK in chat first.** This covers:
  - new crates (`ureq`, `sha2`);
  - Tauri CLI and NSIS;
  - fetching the GPL text;
  - the real 2.8 GB download in Task 8.

  Enabling features of the `windows` crate is fine.
- **Anti-cheat:**
  - Nothing here touches the game. Keys stay read-only.
  - Links open with `ShellExecuteW` on a fixed list of targets, never a URL coming from the UI.
- **Nothing reaches the CABLE during setup.** The headset test beep refuses any device whose name contains `CABLE`. The armed test always uses `Route::HeadsetOnly`, never live voice, and ignores soundboard taps.
- **Test isolation:** tests never open the CABLE, never touch the internet (except the opt-in `RRT_ONLINE=1` check), and never write to `%LOCALAPPDATA%`.
- **Owner's presence:**
  - Never launch the app or run GPU-heavy work (benchmark, `-Gpu` tests) while the owner may be mid-match without their OK.
  - The owner must be present for anything that plays on the headset or opens the mic.
- **Pinned downloads** (order = download order; `unpacked` = bytes on disk after unpacking, measured in Task 2):

  | id | label (PT) | url | size | sha256 |
  |---|---|---|---|---|
  | `whisper` | `modelo de fala (Whisper)` | `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium-q8_0.bin` | 823369779 | `42a1ffcbe4167d224232443396968db4d02d4e8e87e213d3ee2e03095dea6502` |
  | `vad` | `detector de voz` | `https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin` | 885098 | `29940d98d42b91fbd05ce489f3ecf7c72f0a42f027e4875919a28fb4c04ea2cf` |
  | `kokoro` | `voz em inglês (Kokoro)` | `https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx` | 325532387 | `7d5df8ecf7d4b1878015a32686053fd0eebe2bc377234608764cc0ef3636a6c5` |
  | `voices` | `vozes da Kokoro` | `https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/voices-v1.0.bin` | 28214398 | `bca610b8308e8d99f32e6fe4197e7ec01679264efed0cac9140fe9c29f1fbf7d` |
  | `onnxruntime` | `ONNX Runtime` | `https://files.pythonhosted.org/packages/48/9e/f95af15627c8b9f866f2e372e467a9f1e14e7ebec224ed4b8e71ce970c81/onnxruntime_gpu-1.22.0-cp312-cp312-win_amd64.whl` | 214923964 | `89cfd71e1ba17a4668e8770e344f22cde64bfd70b2ad3d03b8a390d4414b5995` |
  | `cudnn` | `cuDNN (NVIDIA)` | `https://files.pythonhosted.org/packages/3e/fe/ed733d2337cdde5af83f6520778c90d5fe6bd5e5cbca16e368e8392ae5f8/nvidia_cudnn_cu12-9.29.0.40-py3-none-win_amd64.whl` | 698319054 | `69e3b98a4307d9981cdb9503e252a9c7d1d760ded838b5728db98b714ba97088` |
  | `cublas` | `cuBLAS (NVIDIA)` | `https://files.pythonhosted.org/packages/20/e2/fc9a0e985249d873150276d5afb02e39a66817fedbf1a385724393e505ed/nvidia_cublas_cu12-12.9.2.10-py3-none-win_amd64.whl` | 553162896 | `623f43027d40d44ceadf0043f002bd25cf353e8f13ce90b9a87057019f560661` |
  | `cufft` | `cuFFT (NVIDIA)` | `https://files.pythonhosted.org/packages/20/ee/29955203338515b940bd4f60ffdbc073428f25ef9bfbce44c9a066aedc5c/nvidia_cufft_cu12-11.4.1.4-py3-none-win_amd64.whl` | 200067309 | `8e5bfaac795e93f80611f807d42844e8e27e340e0cde270dcb6c65386d795b80` |

  Only if Task 2 says so: `nvrtc` · `compilador CUDA (NVIDIA)` · `https://files.pythonhosted.org/packages/52/de/823919be3b9d0ccbf1f784035423c5f18f4267fb0123558d58b813c6ec86/nvidia_cuda_nvrtc_cu12-12.9.86-py3-none-win_amd64.whl` · 76408187 · `72972ebdcf504d69462d3bcd67e7b81edd25d0fb85a2c46d3ea3517666636349`.
- **Where each download goes:**

  | id | install path |
  |---|---|
  | `whisper`, `vad` | `models/whisper/<file>` |
  | `kokoro`, `voices` | `models/kokoro/<file>` |
  | `onnxruntime` | `onnxruntime/capi/` → `runtime/`: `onnxruntime.dll`, `onnxruntime_providers_cuda.dll`, `onnxruntime_providers_shared.dll` |
  | `cudnn` | `nvidia/cudnn/bin/` → `runtime/`: every `.dll` |
  | `cublas` | `nvidia/cublas/bin/` → `runtime/`: `cublas64_12.dll`, `cublasLt64_12.dll` |
  | `cufft` | `nvidia/cufft/bin/` → `runtime/`: `cufft64_11.dll` |
  | `nvrtc` | `nvidia/cuda_nvrtc/bin/` → `runtime/`: every `.dll` |
- **PT-BR copy (exact):**

  | Situation | Text |
  |---|---|
  | No NVIDIA | `Por enquanto o tradutor só funciona com placas NVIDIA. Suporte a AMD está nos planos.` |
  | Old driver | `Driver {v}: atualize o driver da NVIDIA (precisa do 528 ou mais novo).` |
  | Driver OK | `Driver {v} (precisa de 528 ou mais novo)` |
  | Old card | `A placa {name} é antiga demais: o tradutor precisa de uma RTX 20, GTX 16 ou mais nova.` |
  | Card OK | `Placa {name} · {gb} GB` |
  | Small VRAM | `Placa {name} · {gb} GB (o jogo pode ficar mais pesado)` |
  | Disk OK | `Espaço livre: {free} GB (precisa de {need} GB)` |
  | Low disk | `Espaço livre: {free} GB. Libere mais {more} GB para baixar os arquivos.` |
  | Nothing to download | `Arquivos já baixados` |
  | Offline | `Sem internet, tentando de novo…` |
  | Corrupt | `O arquivo {label} veio corrompido. Tente de novo mais tarde.` |
  | Site changed | `Um dos sites de download mudou. Avise quem te mandou o programa.` |
  | Disk full mid-way | `Falta espaço no disco: libere {n} GB e tente de novo.` |
  | Test beep on the CABLE | `O fone não pode ser o CABLE.` |
- **Thresholds:**
  - driver major ≥ 528;
  - compute capability ≥ 7.5;
  - VRAM below 6000 MiB only warns;
  - GB shown = GiB (1024³), free rounded down, needed rounded up.
- **Commands:**
  - Tests: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test-engine.ps1` (`-Gpu` with the owner's OK).
  - App tests: `. .\scripts\rust-env.ps1; cargo test -p rrt-app`.
  - Always run `Set-Location C:\Users\luanc\OneDrive\Documents\tts-robrun` first.
- **Commits** end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- **Branch:** `first-run`. Merge only when the owner asks.

## Review Focus

1. **The owner's dev data counts as installed.** `rust-data` has no `installed.toml`, and its cuBLAS comes from the CUDA toolkit, so sizes differ from the wheel. The app must start the engine as today, not ask to download. Test: `dev_data_without_record_counts_as_installed` (Task 3).
2. **A friend closes the app mid-download and reopens it.** The `.part` is resumed, not restarted, and the screens start again at 1 with the download continuing. Test: `resumes_from_the_part_file` (Task 4), plus the restart check in Task 8.
3. **A server ignores `Range` (200 instead of 206)** or the connection drops mid-file. The file still ends up exactly right, with no duplicated bytes. Tests: `server_ignoring_range_restarts_cleanly`, `connection_drop_resumes_after_retry` (Task 4).
4. **T pressed during the final test with translation off, or a sound key pressed.** Nothing goes to the CABLE. Tests: `armed_test_never_goes_live_or_to_the_game`, `taps_are_ignored_while_the_test_is_armed` (Task 6).
5. **A PC without NVIDIA.** The app shows the AMD message instead of dying at load because of `cudart64_12.dll`. Unit test: `no_nvidia_blocks_with_the_amd_message` (Task 5). The process start itself is checked by hand in Task 10, with plan B (installer refuses) if needed.

---

### Task 1: Small engine changes the installer needs

**Files:**
- Modify: `crates/engine/src/settings.rs` (field `setup_done`)
- Modify: `crates/engine/src/paths.rs` (espeak next to the exe; drop `kokoro_vocab`)
- Create: `crates/engine/assets/kokoro-vocab.json` (copy of `%USERPROFILE%\.tts-robrun\spike-rust\vocab.json`, 1144 bytes)
- Modify: `crates/engine/src/tts.rs` (vocab from `include_str!`)
- Modify: `crates/engine/src/runtime.rs` (`REQUIRED` without `cudart64_12.dll`)
- Modify: `scripts/rust-dev-setup.ps1` (stop copying `vocab.json`)

**Interfaces:**
- Produces:
  - `Settings.setup_done: bool`. `Settings::default()` gives `false`; an existing file without the field gives `true`.
  - `DataDir::espeak_dir(&self) -> PathBuf` and `DataDir::espeak_dir_in(&self, exe_dir: Option<&Path>) -> PathBuf`. They return `exe_dir/espeak` if `exe_dir/espeak/espeak-ng.dll` exists, else `root/espeak`.
  - `espeak_dll()` and `espeak_data_parent()` derive from `espeak_dir()`.

- [ ] **Step 1: Failing tests.**

```rust
// settings.rs
#[test]
fn setup_done_is_false_only_for_a_new_pc() {
    assert!(!Settings::default().setup_done);
    let d = tempfile::tempdir().unwrap();
    assert!(Settings::load(&write(&d, "talk_key = \"T\"\n")).unwrap().setup_done, "old file = done");
    assert!(!Settings::load(&d.path().join("missing.toml")).unwrap().setup_done);
}

// paths.rs
#[test]
fn espeak_next_to_the_exe_wins() {
    let (exe, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let dir = DataDir { root: data.path().to_path_buf() };
    assert_eq!(dir.espeak_dir_in(Some(exe.path())), data.path().join("espeak"));
    std::fs::create_dir_all(exe.path().join("espeak")).unwrap();
    std::fs::write(exe.path().join("espeak/espeak-ng.dll"), b"x").unwrap();
    assert_eq!(dir.espeak_dir_in(Some(exe.path())), exe.path().join("espeak"));
}
```

- [ ] **Step 2:** Run `scripts/test-engine.ps1`. Expected: compile failure (no field, no method).
- [ ] **Step 3: Implement.**
  - `#[serde(default = "yes")] pub setup_done: bool`, with `fn yes() -> bool { true }`. The field-level default wins over the struct-level one.
  - `espeak_dir()` uses `std::env::current_exe()` → parent.
  - `Tts::load` parses `include_str!("../assets/kokoro-vocab.json")`.
  - Remove `DataDir::kokoro_vocab`.
- [ ] **Step 4:** Run `scripts/test-engine.ps1`. Expected: all pass (196 + 2).
- [ ] **Step 5: Commit.** `feat(engine): setup_done flag, bundled vocab, espeak next to the exe`.

### Task 2: Measure the trimmed runtime (owner's OK for a GPU run)

**Files:**
- Create: `docs/superpowers/benchmarks/2026-12-04-rust-etapa5-runtime-enxuto.md`

- [ ] **Step 1: Ask the owner in chat** whether a ~2-minute GPU benchmark can run now (they are not mid-match). Wait for a yes.
- [ ] **Step 2: Build the trimmed data dir.**
  - Create `%USERPROFILE%\.tts-robrun\trim-data` holding NTFS hard links (`New-Item -ItemType HardLink`) to every file of `rust-data`.
  - From `runtime\`, link only the files the Global Constraints list (for `cudnn`: every `cudnn*64_9.dll`).
  - So it has no `nvrtc*`, `nvJitLink*`, `curand*`, `cufftw*`, `nvblas*`, `onnxruntime_providers_tensorrt.dll` or `cudart64_12.dll`.
- [ ] **Step 3: Run the benchmark twice.**
  - Full: `. .\scripts\rust-env.ps1; cargo run -p rrt-engine --release --bin benchmark`.
  - Trimmed: the same with `$env:RRT_DATA_DIR = "$env:USERPROFILE\.tts-robrun\trim-data"`.
  - Expected: both finish. The trimmed medians are within +5% of the full ones and inside the §9 targets (500/550/900 ms, VRAM ≤ 2000 MB).
- [ ] **Step 4: Decide.**
  - Within +5%: the `nvrtc` item stays out.
  - Otherwise: add the `nvrtc` row from Global Constraints to the manifest in Task 3, and ledger it as a ruling.
  - Either way, record each item's unpacked size in the doc. For `cudnn`/`onnxruntime`/`cufft`, sum the linked files; for `cublas`, use the wheel's numbers in Task 8 (the dev copies differ) and estimate with the dev copy for now.
- [ ] **Step 5: Commit** the doc. `docs: stage 5 trimmed-runtime benchmark`.

### Task 3: Download manifest and install check

**Files:**
- Create: `crates/engine/src/setup/mod.rs`, `crates/engine/src/setup/manifest.rs`
- Modify: `crates/engine/src/lib.rs` (`pub mod setup;`)

**Interfaces:**
- Produces:

```rust
pub enum Unpack {
    File { to: String },                                    // rel path under the data root
    Zip { dir: String, only: Vec<String>, to: String },     // only empty = every .dll in dir
}
pub struct Item { pub id: String, pub label: String, pub url: String, pub size: u64,
                  pub sha256: String, pub unpacked: u64, pub unpack: Unpack,
                  pub expect: Vec<String> }                 // rel paths that must exist once installed
pub fn items() -> Vec<Item>;                                // Global Constraints table, in order
pub fn missing(root: &Path, items: &[Item]) -> Vec<Item>;
pub fn record_installed(root: &Path, id: &str, files: &[(String, u64)]) -> Result<(), EngineError>;
pub fn required_free(missing: &[Item]) -> u64;              // Σ unpacked + largest Zip size + 1 GiB
pub const GIB: u64 = 1 << 30;
```

- **`installed.toml` at the data root:** one table per id, mapping rel path → size, written atomically (tmp + rename).
- **When an item counts as missing:**
  - a `File` item: the file is absent, or its size ≠ `size`;
  - a `Zip` item: any `expect` file is absent, or its size ≠ the size recorded for it (when there is a record).

- [ ] **Step 1: Failing tests.**

```rust
#[test] fn fresh_install_needs_about_6_gb() {
    let need = required_free(&items());
    assert!(need > 5 * GIB && need <= 6 * GIB, "{need}");
    assert_eq!(required_free(&[]), 0);
}
#[test] fn missing_lists_absent_and_wrong_size_files() // root with whisper at full size and vad 1 byte short → vad and every other item missing, whisper not
#[test] fn dev_data_without_record_counts_as_installed() // every expect file present (any size), no installed.toml → missing() is empty
#[test] fn recorded_size_mismatch_is_missing() // record cufft64_11.dll = 10, file has 9 bytes → cufft missing
#[test] fn items_are_the_pinned_ones() // ids in order whisper,vad,kokoro,voices,onnxruntime,cudnn,cublas,cufft; every sha256 is 64 hex chars; every url https
```

- [ ] **Step 2:** Run. Expected: compile failure.
- [ ] **Step 3: Implement** with the values from Global Constraints and the unpacked sizes from Task 2.
  - `cudnn`'s `expect` lists the 10 `cudnn*64_9.dll` names now in `rust-data\runtime`.
  - Also add an opt-in online check, `manifest_sources_answer`. It runs only when `RRT_ONLINE=1`, otherwise it prints "skipped". It sends a HEAD (following redirects) to every url and checks the content length equals `size`. It needs `ureq`, so write it in Task 4.
- [ ] **Step 4:** Run. Expected: pass.
- [ ] **Step 5: Commit.** `feat(engine): download manifest and install check`.

### Task 4: Resumable downloader (owner's OK for `ureq` + `sha2`)

**Files:**
- Create: `crates/engine/src/setup/download.rs`
- Modify: `crates/engine/Cargo.toml`

**Interfaces:**
- Consumes: Task 3 (`Item`, `Unpack`, `record_installed`, `GIB`).
- Produces:

```rust
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Phase { Downloading, Verifying, Unpacking, Offline, Done, Failed(String) }
#[derive(Debug, Clone, Serialize)]
pub struct Progress { pub done: u64, pub total: u64, pub label: String, pub phase: Phase }
pub struct Downloader {
    pub root: PathBuf,
    pub retry: Duration,                                     // app: 5 s; tests: 10 ms
    pub stall: Duration,                                     // no bytes for this long = offline; app: 30 s
    pub free_space: Box<dyn Fn(&Path) -> u64 + Send + Sync>,
}
impl Downloader {
    /// Downloads, verifies and installs `items` in order. Err carries the PT-BR message
    /// (Global Constraints); cancel returns Err("cancelado") without a Failed progress.
    pub fn run(&self, items: &[Item], cancel: &AtomicBool,
               on_progress: &mut dyn FnMut(&Progress)) -> Result<(), String>;
}
```

- **How `run` behaves:**
  - `.part` files live in `root/downloads/<id>.part`.
  - **`Range` handling:**
    - send `Range: bytes=<len>-` when a `.part` exists;
    - 206 → append; 200 → truncate and write from 0; 416 → treat the `.part` as complete.
  - **Errors:**
    - Network errors, 5xx and stalls → `Offline` progress, sleep `retry`, try again, forever until cancel.
    - 4xx other than 416 → `Site changed`.
    - SHA-256 mismatch → delete the `.part` and download once more from 0. A second mismatch → `Corrupt`.
  - **Disk:**
    - Before each item, check `free_space(root) >= item.size - part_len + item.unpacked`. If it fails, report `Falta espaço…` with the shortfall rounded up in GiB.
    - An OS error 112 (disk full) while writing gives the same message.
  - **Install:**
    - A `File` item is renamed into place.
    - A `Zip` item: extract only the listed entries (flat) into `to`, record them, then delete the `.part`.
  - **Progress:** `done`/`total` count the bytes of all `items` together (items already done count fully). Emit it at most every 100 ms plus on every phase change. The last emit is `Done`.

- [ ] **Step 1: Ask the owner in chat** to OK adding `ureq = "3"` and `sha2 = "0.10"` (download from crates.io). Wait for a yes, then `cargo add`.
- [ ] **Step 2: Failing tests**, against a test HTTP server.
  - The server is a `std::net::TcpListener` on `127.0.0.1:0`, in the test module. It serves one body and records each request's `Range` header.
  - Modes: `Normal`, `DropFirstAfter(n)`, `IgnoreRange`, `Status(404)`, `WrongBytes`.

```rust
#[test] fn downloads_and_verifies_a_file()            // File item lands at `to`; no .part left; last progress Done with done == total
#[test] fn resumes_from_the_part_file()               // .part holds the first half → server saw "bytes=<half>-"; file correct
#[test] fn connection_drop_resumes_after_retry()      // DropFirstAfter(1000) → an Offline progress was seen; file correct
#[test] fn server_ignoring_range_restarts_cleanly()   // IgnoreRange with a half .part → file correct, exact length
#[test] fn wrong_hash_retries_once_then_fails()       // WrongBytes → Err == "O arquivo <label> veio corrompido. Tente de novo mais tarde."; 2 full requests; no .part
#[test] fn missing_file_says_the_site_changed()       // Status(404) → Err == "Um dos sites de download mudou. Avise quem te mandou o programa."
#[test] fn not_enough_space_stops_before_downloading() // free_space = 1 MiB → Err starts "Falta espaço no disco: libere "; server saw 0 requests
#[test] fn zip_item_extracts_only_the_listed_dlls_and_deletes_the_wheel()
    // zip (built with the zip crate) with nvidia/cudnn/bin/a.dll, b.dll, nvidia/cudnn/include/x.h, only empty
    // → runtime/a.dll, runtime/b.dll exist, no x.h, no .part, installed.toml records both sizes, missing() is empty
#[test] fn cancel_stops_quietly()                     // cancel set before run → Err("cancelado"), no Failed progress
```

- [ ] **Step 3:** Run. Expected: fail (no `Downloader`).
- [ ] **Step 4: Implement**, plus `manifest_sources_answer` (Task 3).
- [ ] **Step 5:** Run `scripts/test-engine.ps1`. Expected: all pass.
- [ ] **Step 6: Run the online check once.** `$env:RRT_ONLINE=1; cargo test -p rrt-engine manifest_sources_answer -- --nocapture`. Expected: 8 OK lines. These are HEAD requests only, so they need no extra OK.
- [ ] **Step 7: Commit.** `feat(engine): resumable downloader with SHA-256`.

### Task 5: PC check (nvml + free disk)

**Files:**
- Create: `crates/engine/src/setup/pc.rs`
- Modify: `crates/engine/Cargo.toml` (`windows` feature `Win32_Storage_FileSystem`)

**Interfaces:**
- Produces:

```rust
pub struct GpuInfo { pub name: String, pub vram_mb: u64, pub compute: (u32, u32) }
pub struct NvidiaInfo { pub driver: String, pub gpus: Vec<GpuInfo> }
pub fn query_nvidia() -> Result<NvidiaInfo, String>;   // Err = no usable NVIDIA (no nvml.dll, init failed, 0 GPUs)
pub fn free_space(path: &Path) -> u64;                 // nearest existing ancestor; 0 on error
#[derive(Serialize, Clone, Copy, PartialEq, Debug)] pub enum Level { Ok, Warn, Block }
#[derive(Serialize, Clone, Copy, PartialEq, Debug)] pub enum Link { NvidiaDrivers }
#[derive(Serialize, Clone, Debug)] pub struct CheckLine { pub level: Level, pub text: String, pub link: Option<Link> }
#[derive(Serialize, Clone, Debug)] pub struct PcReport { pub lines: Vec<CheckLine>, pub blocked: bool }
pub fn check_pc(nvidia: &Result<NvidiaInfo, String>, free: u64, required: u64) -> PcReport;
```

- **How `check_pc` decides:**
  - Err from `query_nvidia` → one `Block` line with the AMD message.
  - Otherwise, pick the GPU with the most VRAM among those with compute ≥ (7,5). If none, block with the old-card message, naming the one with the most VRAM.
  - Then the driver line (major = digits before the first `.`).
  - Then the disk line: `required == 0` → `Arquivos já baixados`.
  - `blocked` = any line is `Block`. The old-driver line carries `link: Some(NvidiaDrivers)`.
- **`query_nvidia`:**
  - Load `nvml.dll` with `libloading`, first from the system search path, then from `C:\Program Files\NVIDIA Corporation\NVSMI\nvml.dll`.
  - Calls: `nvmlInit_v2`, `nvmlSystemGetDriverVersion`, `nvmlDeviceGetCount_v2`, `nvmlDeviceGetHandleByIndex_v2`, `nvmlDeviceGetName`, `nvmlDeviceGetMemoryInfo`, `nvmlDeviceGetCudaComputeCapability`, `nvmlShutdown`. All read-only.

- [ ] **Step 1: Failing tests** (pure). Fixture: `rtx(name, vram_mb, compute)`, `free = 80 * GIB`, `required = 6 * GIB`.

```rust
#[test] fn no_nvidia_blocks_with_the_amd_message()  // lines == [Block "Por enquanto o tradutor só funciona com placas NVIDIA. Suporte a AMD está nos planos."]
#[test] fn healthy_pc_passes()                     // RTX 3060 12288 MB (8,6), driver "566.36" → texts ["Placa NVIDIA GeForce RTX 3060 · 12 GB", "Driver 566.36 (precisa de 528 ou mais novo)", "Espaço livre: 80 GB (precisa de 6 GB)"], blocked false
#[test] fn old_driver_blocks()                     // "527.56" → Block "Driver 527.56: atualize o driver da NVIDIA (precisa do 528 ou mais novo).", link NvidiaDrivers
#[test] fn pre_turing_card_blocks()                // GTX 1080 (6,1) only → Block "A placa NVIDIA GeForce GTX 1080 é antiga demais: o tradutor precisa de uma RTX 20, GTX 16 ou mais nova."
#[test] fn small_vram_only_warns()                 // RTX 3050 4096 MB → Warn "Placa NVIDIA GeForce RTX 3050 · 4 GB (o jogo pode ficar mais pesado)", blocked false
#[test] fn low_disk_blocks_with_how_much_to_free() // free 3.5 GiB, required 5.4 GiB → Block "Espaço livre: 3 GB. Libere mais 2 GB para baixar os arquivos."
#[test] fn picks_the_best_card()                   // GTX 1080 (6,1) 8192 + RTX 2060 (7,5) 6144 → "Placa NVIDIA GeForce RTX 2060 · 6 GB"
#[test] #[ignore] fn nvml_sees_this_pc()           // query_nvidia() is Ok with ≥1 GPU; print it
```

- [ ] **Step 2:** Run. Expected: compile failure.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** Run `scripts/test-engine.ps1`. Expected: pass. Then `cargo test -p rrt-engine nvml_sees_this_pc -- --ignored --nocapture`. Expected: the owner's RTX 4060 and the driver version (read-only, no GPU load).
- [ ] **Step 5: Commit.** `feat(engine): NVIDIA and disk check for the first run`.

### Task 6: App backend for the first run

**Files:**
- Create: `app/src-tauri/src/setup_flow.rs` (pure rules + tests)
- Create: `app/src-tauri/src/setup_host.rs` (commands, download thread, meter, beep)
- Modify: `app/src-tauri/src/engine_host.rs`:
  - `ui_ready` gating;
  - engine start callable from the setup;
  - test mode in the key handler;
  - `get_settings` and `set_settings` without the engine.
- Modify: `app/src-tauri/src/main.rs` (register commands)
- Modify: `crates/engine/src/recorder.rs` (`RecordBuffer::level`, `Recorder::level`)
- Modify: `crates/engine/Cargo.toml` (`windows` feature `Win32_UI_Shell`)

**Interfaces:**
- Consumes: Tasks 1, 3, 4, 5.
- Produces (setup_flow):

```rust
pub enum Startup { Engine, FirstRun, Repair }
pub fn startup(setup_done: bool, missing: usize) -> Startup;
pub enum TalkMode { Translate(Route), Live }
pub fn talk_allowed(rule_allows: bool, fg: Foreground, test_armed: bool) -> bool; // rule_allows || (test_armed && fg == App)
pub fn talk_mode(test_armed: bool, translation_on: bool) -> TalkMode;              // armed → Translate(HeadsetOnly)
pub fn tap_allowed(test_armed: bool) -> bool;                                       // !test_armed
pub fn is_cable(device: &str) -> bool;                                              // contains "CABLE", any case
```

- Produces (engine): `RecordBuffer::level(&self) -> f32` and `Recorder::level(&self) -> f32`. They give the peak |sample| of the last pushed block, 0..=1.
- Produces (commands and events, all PT-BR errors). Events: `setup://needed {first_run: bool}`, `setup://progress Progress`, `setup://level f32` (every 50 ms while metering).

  | Command | What it does |
  |---|---|
  | `setup_check_pc() -> PcReport` | Async. Runs `check_pc(&query_nvidia(), free_space(&root), required_free(&missing))`. If not blocked and something is missing, starts the download thread once. If nothing is missing, emits a `Done` progress. |
  | `setup_retry_download()` | Starts the download again after a `Failed` progress. |
  | `setup_find_cable() -> Option<String>` | The first output whose name contains "CABLE Input", any case. |
  | `setup_devices() -> SetupDevices { inputs, outputs, mic, headset, default_output_is_cable }` | The preselection: `settings.mic` or the Windows default input. `settings.headset` or the Windows default output, but `""` when that `is_cable`. |
  | `setup_meter(mic: Option<String>)` | Some opens a `Recorder` and a thread emits `setup://level`; None closes it. |
  | `setup_test_beep(headset: String, volume: f32)` | 0.3 s of 440 Hz on a fresh `MixerOutput`, dropped when `SoundEnded` arrives. Refuses `is_cable`. |
  | `setup_start_engine()` | Spawns the same start as `ui_ready`'s engine branch, at most once per run. |
  | `setup_arm_test(on: bool)` | Arms or disarms the final-test mode. |
  | `setup_finish()` | Sets `setup_done = true` through the same save path as `set_settings`, and disarms. |
  | `open_link(target: LinkTarget)` | `ShellExecuteW` "open" on a fixed target (table below). |

  | `LinkTarget` | Opens |
  |---|---|
  | `VbCable` | `https://vb-audio.com/Cable/` |
  | `NvidiaDrivers` | `https://www.nvidia.com/pt-br/drivers/` |
  | `SoundSettings` | `ms-settings:sound` |

- [ ] **Step 1: Failing tests.**

```rust
// setup_flow.rs
#[test] fn first_run_until_done()  // startup(false, 0) == FirstRun; startup(false, 3) == FirstRun
#[test] fn repair_when_files_are_missing() // startup(true, 2) == Repair; startup(true, 0) == Engine
#[test] fn armed_test_never_goes_live_or_to_the_game() {
    assert!(matches!(talk_mode(true, false), TalkMode::Translate(Route::HeadsetOnly)));
    assert!(matches!(talk_mode(true, true), TalkMode::Translate(Route::HeadsetOnly)));
    assert!(matches!(talk_mode(false, true), TalkMode::Translate(Route::Game)));
    assert!(matches!(talk_mode(false, false), TalkMode::Live));
}
#[test] fn armed_test_works_with_the_app_focused() // talk_allowed(false, App, true); !talk_allowed(false, App, false); !talk_allowed(false, Other, true)
#[test] fn taps_are_ignored_while_the_test_is_armed() // !tap_allowed(true) && tap_allowed(false)
#[test] fn test_beep_refuses_the_cable() // is_cable("CABLE Input (VB-Audio Virtual Cable)") && !is_cable("Fones de ouvido (HyperX Cloud II)")

// recorder.rs
#[test] fn level_follows_the_last_block() // push [0.1, -0.5] (mono) → level 0.5; push [0.2] → 0.2
```

- [ ] **Step 2:** Run `cargo test -p rrt-app` and `scripts/test-engine.ps1`. Expected: compile failures.
- [ ] **Step 3: Implement the pure parts and `level`.** Run both. Expected: pass.
- [ ] **Step 4: Wire it.**
  - **`ui_ready`:**
    - load the settings (an error stays fatal as today);
    - compute `missing(&dir.root, &items())`;
    - `Engine` → today's spawn;
    - otherwise emit `setup://needed`.
  - **Key handler:**
    - the `allowed` closure uses `talk_allowed`;
    - on press, `talk_mode` decides; store `test_hold` (an `AtomicBool`, like `live_hold`);
    - on release, use `Route::HeadsetOnly` when `test_hold.swap(false)`;
    - `KeyEvent::Tap` returns early unless `tap_allowed`.
  - **Settings without the engine:**
    - `get_settings` falls back to `Settings::load` when the engine is not running;
    - `set_settings` without the engine validates, checks keys, saves and emits `engine://settings`.
  - **Download thread:** `Downloader { retry: 5 s, stall: 30 s, free_space: pc::free_space }`. Its cancel flag is set on window close.
- [ ] **Step 5:** Run `cargo test -p rrt-app` and `cargo build -p rrt-app --release`. Expected: pass, and the build succeeds.
- [ ] **Step 6: Commit.** `feat(app): first-run commands, download thread and headset-only test mode`.

### Task 7: First-run screens

**Files:**
- Modify: `app/ui/index.html` (`<main id="setup" hidden>` with `section[data-step]` 1–5 and `repair`, the `#dl-strip` footer strip, and the ⚙ button "Refazer a configuração inicial")
- Modify: `app/ui/main.js`
- Modify: `app/ui/style.css`
- Modify: `.superpowers/ui-harness/stub.js` (fake `setup_*` commands and events)

**Interfaces:**
- Consumes: Task 6 commands and events, plus the existing `engine://notification`.

**Behaviour.** The copy follows `.superpowers/brainstorm/onboarding.html`, with the exact strings from Global Constraints for the check lines.

- **`setup://needed {first_run}`:**
  - `true` → screen 1;
  - `false` → screen `repair`, which:
    - shows "Baixando arquivos que faltam";
    - calls `setup_check_pc`, which starts the download (a blocked report shows its lines and "Fechar");
    - shows the progress;
    - on `Done` calls `setup_start_engine` and then shows home.
- **Screen 1:**
  - calls `setup_check_pc`;
  - renders the lines (✓ / ! / ✕), with a "Abrir site ↗" button on lines with a link;
  - when blocked, only "Fechar" (closes the app);
  - otherwise "Continuar →", plus the download line "↓ Baixando… {done} de {total} GB".
- **Screen 2:**
  - `setup_find_cable`;
  - the steps from the draft;
  - "Abrir site ↗" (`VbCable`) and "Conferir de novo";
  - "Continuar →" only when the cable is found.
- **Screen 3:**
  - `setup_devices`;
  - the two lists and the volume slider (30%);
  - the meter bar driven by `setup://level`: start on entering the screen and when the mic changes, stop on leaving;
  - "▶ Tocar teste" → `setup_test_beep`;
  - "Saída para o jogo: {cable} detectado";
  - "Continuar →" saves through `set_settings` (mic, headset, `use_headset = headset != ""`, `headset_volume`).
- **Screen 4:**
  - the three Rob Run steps;
  - the CABLE-default warning with "Abrir configurações de som ↗" when `default_output_is_cable`;
  - the current keys (talk, profile, summon) and "dá para mudar depois na ⚙";
  - the button "Já ajustei →".
- **Screen 5:**
  - Until `Done`, shows the progress. Then `setup_start_engine` (only if the engine is not running) and "Carregando os modelos na placa…" until the first `Ready`.
  - Then `setup_arm_test(true)` and "Segure T e fale".
  - On `Speaking {en, latency_ms}`, shows the English line and "saiu no seu fone · {s} s". `Ignored` and `Error` show their text.
  - There is no Portuguese line. Whisper's `translate` mode returns only English, and transcribing as well would cost a second pass. Ruling, to tell the owner; the spec §5 mentions both.
  - "Testar de novo" clears the result.
  - "Tudo certo, começar!" → `setup_finish` → home.
  - Leaving the screen disarms the test.
- **Navigation:**
  - "← Voltar" on screens 2–5.
  - `#dl-strip` shows the progress on screens 2–5 while not `Done`. `Failed` shows the message and "Tentar de novo" (`setup_retry_download`).
- **"Refazer" (⚙):** shows screen 1 with an extra "✕" that returns home (the engine is running).

- [ ] **Step 1: Build the harness.**
  - Stub every Task 6 command with canned data: a healthy report, a blocked report, the CABLE missing then found, two mics, progress ticking, `Speaking` after an armed T.
  - Rebuild with `.superpowers/ui-harness/build.sh`.
- [ ] **Step 2: Walk the screens in the in-app browser.** Load the harness, call `resize_window` 380 wide, and walk screens 1→5 plus `repair`, blocked and failed. Take a screenshot of each.
  - Expected: nothing overflows 380 px. Every string matches Global Constraints and the draft. Buttons appear and hide as described.
- [ ] **Step 3: Check the real app** with the owner's OK.
  - Launch with `RRT_DATA_DIR` set to a copy of `rust-data` whose `settings.toml` has `setup_done = false`.
  - Walk screens 1–4. Screen 3's meter and beep need the owner on the headset.
  - Download nothing: every file is present, so screen 1 shows "Arquivos já baixados".
- [ ] **Step 4: Commit.** `feat(ui): first-run screens and repair screen`.

### Task 8: End-to-end first run in dev (owner's OK: real 2.8 GB download)

- [ ] **Step 1: Ask the owner in chat** for:
  - the 2.8 GB download from the official sources into `%USERPROFILE%\.tts-robrun\fresh-data`;
  - launching the app (they are on the headset for screen 5).

  Wait for a yes.
- [ ] **Step 2: Prepare the empty data dir.**
  - Create an empty `fresh-data`.
  - Copy `rust-data\espeak` next to `%CARGO_TARGET_DIR%\release\rrt-app.exe` as `espeak\` (the installer's layout).
  - Launch with `$env:RRT_DATA_DIR` pointing at `fresh-data` (cudart still comes from `boot\` on PATH).
- [ ] **Step 3: Close the app mid-download and reopen.**
  - With the `cudnn` `.part` at 100–400 MB, close the app and reopen it.
  - Expected: screen 1 again, and the `.part` grows from where it was. Check the file size before and after.
- [ ] **Step 4: Finish the run.**
  - Let it finish and walk screens 2–5. Screen 5: the owner holds T with the app focused and hears the English **only on the headset**.
  - Expected:
    - every SHA-256 matches;
    - `fresh-data\runtime` holds only the listed DLLs;
    - `installed.toml` exists;
    - after "Tudo certo, começar!", reopening the app goes straight to home.
  - Write the real unpacked sizes of `cublas` into the manifest if they differ from Task 2's estimate.
- [ ] **Step 5: Benchmark the fresh data.** Run the benchmark with `RRT_DATA_DIR=fresh-data`. Expected: inside the §9 targets. Add the row to the Task 2 doc.
- [ ] **Step 6: Commit** any manifest fix. `fix(engine): measured unpacked sizes` (only if changed).

### Task 9: Installer (owner's OK: Tauri CLI, NSIS, GPL text)

**Files:**
- Modify: `app/src-tauri/tauri.conf.json` (bundle)
- Create: `app/src-tauri/installer-hooks.nsh`
- Create: `app/src-tauri/licenses/THIRD-PARTY.txt` and `app/src-tauri/licenses/espeak-ng-COPYING.txt`
- Create: `scripts/build-installer.ps1`
- Modify: `.gitignore` (`/app/src-tauri/bundle-extra/`)

- [ ] **Step 1: Ask the owner in chat** to OK:
  - `cargo install tauri-cli --version "^2" --locked`;
  - NSIS, which the Tauri bundler downloads on its first run;
  - fetching `https://www.gnu.org/licenses/gpl-3.0.txt`.

  Wait for a yes.
- [ ] **Step 2: Bundle config.**
  - `"bundle"`:
    - `"active": true`, `"targets": ["nsis"]`, icon as today;
    - `"resources"`: `bundle-extra/cudart64_12.dll` → `cudart64_12.dll`, `bundle-extra/espeak/` → `espeak/`, `bundle-extra/licenses/` → `licenses/`;
    - `"windows": {"nsis": {"installMode": "currentUser", "languages": ["PortugueseBR"], "installerHooks": "installer-hooks.nsh"}}`.
  - Version stays `0.1.0`.
- [ ] **Step 3: Uninstall hook.**
  - `NSIS_HOOK_POSTUNINSTALL`: when the uninstaller's "delete app data" checkbox is ticked, also `RMDir /r "$LOCALAPPDATA\RobRunTranslator"`.
  - First confirm the checkbox variable's exact name in the bundler's `installer.nsi`, in the cargo registry (`tauri-bundler-*/src/bundle/windows/nsis/installer.nsi`). If no such variable exists, keep the data and ledger a ruling.
- [ ] **Step 4: Notices.**
  - `THIRD-PARTY.txt` (PT-BR) lists:
    - espeak-ng: version from `(Get-Item espeak-ng.dll).VersionInfo`, GPL-3, source `https://github.com/espeak-ng/espeak-ng`;
    - whisper.cpp: MIT;
    - Kokoro: Apache-2.0;
    - ONNX Runtime: MIT;
    - CUDA, cuDNN and cuBLAS: NVIDIA, downloaded from NVIDIA's own packages on first run;
    - `cudart64_12.dll`: redistributed under the CUDA EULA.
  - Save the fetched GPL text as `espeak-ng-COPYING.txt`.
- [ ] **Step 5: `scripts/build-installer.ps1`.**
  - Set `$env:CUDAARCHS = "75;86;89;120"`, dot-source `rust-env.ps1`, then `$env:CARGO_TARGET_DIR = "$env:USERPROFILE\.tts-robrun\target-dist"`.
  - Recreate `app\src-tauri\bundle-extra` from `rust-data\boot\cudart64_12.dll`, `rust-data\espeak\` and `app\src-tauri\licenses\`.
  - Run `cargo tauri build --bundles nsis` in `app\src-tauri`.
  - Print the installer's path and size.
- [ ] **Step 6: Build.** Run it in the background; the first full CUDA build is long.
  - Expected: one `*-setup.exe` under `target-dist\release\bundle\nsis\`.
  - Report its size to the owner. Discord's free limit is 10 MB, so above that the owner uses Drive. Nothing to fix.
- [ ] **Step 7: Commit.** `feat: NSIS installer (current user) with cudart, espeak and notices`.

### Task 10: Clean-account test, no-NVIDIA check, friend guide, README

**Files:**
- Create: `docs/amigos/como-instalar.md`
- Modify: `README.md` (stage 5 section)

- [ ] **Step 1: Owner runs the clean-account test.** Claude's writes to `%LOCALAPPDATA%` are virtualized, so Claude never runs the installer. Hand the owner this checklist:
  1. Create a new local Windows account and log in. Copy the installer there.
  2. Note SmartScreen: take a screenshot of "O Windows protegeu o computador → Mais informações → Executar assim mesmo".
  3. Install. Confirm no admin prompt, and that the Start menu and desktop shortcuts exist.
  4. Walk the 5 screens. The download comes from the internet; VB-Cable is already installed machine-wide.
  5. Play one match with the translator.
  6. Uninstall, with the data checkbox ticked: the program and `%LOCALAPPDATA%\RobRunTranslator` are gone.

  Record the results in the ledger.
- [ ] **Step 2: No-NVIDIA start.**
  - Ask the owner to have the RX 6600 friend (or Windows Sandbox, after an explicit OK to enable the feature) run the installer.
  - Expected: the app opens and shows the AMD message.
  - If it does not open, implement plan B: `NSIS_HOOK_PREINSTALL` aborts with the same message when `$SYSDIR\nvcuda.dll` is missing. Rebuild, then ask the owner whether to repeat the check.
- [ ] **Step 3: Friend guide.** Write `docs/amigos/como-instalar.md` (PT-BR, short):
  - what you need: NVIDIA RTX 20/GTX 16 or newer, ~6 GB of free disk, VB-Cable;
  - the SmartScreen steps, with the owner's screenshot saved as `docs/amigos/smartscreen.png`;
  - what to do if the antivirus complains;
  - that the first open downloads ~2.8 GB.
- [ ] **Step 4: README.** Add a stage 5 section covering `scripts/build-installer.ps1`, where the installer lands, `RRT_ONLINE=1`, and the friend guide.
- [ ] **Step 5: Commit.** `docs: friend install guide and stage 5 README`.
