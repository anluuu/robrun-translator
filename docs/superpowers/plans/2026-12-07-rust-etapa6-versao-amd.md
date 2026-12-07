# Rust Stage 6 (AMD Build, Second Installer) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One codebase builds two installers. The **NVIDIA** installer is unchanged (CUDA). The **AMD** installer has Whisper on Vulkan and Kokoro on DirectML (CPU as fallback). It downloads ~1.2 GB on first run, and the "Seu PC aguenta?" screen works on any card and points to the right installer.

**Architecture:**
- **Engine.** Cargo features `nvidia` (default) and `amd`, mutually exclusive, pick the backends at compile time.
  - A `gpu` module exposes the build's flavor as a constant.
  - What depends on it:
    - the download list;
    - the runtime DLL check;
    - the Kokoro model path and execution provider;
    - the PC verdict.
  - The PC check reads adapters through DXGI in both builds, plus `nvml` in the NVIDIA build as today.
- **Kokoro on DirectML** needs a model with 3 depthwise `ConvTranspose` nodes rewritten (exact, from the spike). The rewritten model is published once in a `modelos-amd-v1` Release of this repo.
- **Installers.** `scripts/build-installer.ps1 -Gpu amd` builds the AMD one:
  - its own bundle config, without `cudart`;
  - Vulkan SDK;
  - a short target dir.

**Tech Stack:** as in stage 5, plus:
- `whisper-rs` feature `vulkan` and `ort` feature `directml` (existing crates);
- `windows` feature `Win32_Graphics_Dxgi`;
- Vulkan SDK 1.4.363.1 (installed at `C:\VulkanSDK\1.4.363.1`);
- `onnxruntime-directml` 1.24.4;
- the `onnx` Python package, already in `%USERPROFILE%\.tts-robrun\venv`, used only to generate the rewritten model.

**Spec:** `docs/superpowers/specs/2026-12-07-rust-etapa6-versao-amd-design.md` (approved). Parent spec: `docs/superpowers/specs/2026-12-03-tradutor-rust-design.md`. Spike: branch `spike/amd` (worktree `%USERPROFILE%\.tts-robrun\spike-amd`) and `docs/superpowers/benchmarks/2026-12-07-spike-amd.md`.

## Global Constraints

- **Language and editing:**
  - Code, identifiers, comments and commits in English; UI and friend docs in PT-BR.
  - Edit source with Edit/Write, never Get-Content/Set-Content.
  - Line endings: `index.html`, `main.js`, `style.css` and `main.rs` are CRLF; the other `.rs` files and new files are LF.
- **The NVIDIA build must not change behavior:**
  - same DLLs, same execution providers, same messages, except the no-NVIDIA verdict text (Task 3);
  - its test count only grows;
  - its benchmark matches the run before this stage.
- **Owner's OK in chat first** for:
  - downloads;
  - launching the app;
  - GPU-heavy runs (benchmark, `-Gpu` tests);
  - anything published on GitHub: the `modelos-amd-v1` Release, the v0.2.0 Release, any push. The repo is public.
- **Anti-cheat:** nothing touches the game. Keys stay read-only. Links open only through the fixed `LinkTarget` list.
- **Audio safety:** nothing reaches the CABLE during setup; tests never open the CABLE.
- **Building the AMD flavor:**
  - `VULKAN_SDK=C:\VulkanSDK\1.4.363.1` with its `Bin` on PATH;
  - `CARGO_TARGET_DIR` no longer than `%USERPROFILE%\rvk`, because whisper.cpp's shader generator breaks MSBuild's 260-character limit (FTK1011) in longer dirs;
  - cargo flags `--no-default-features --features amd`.
- **Dev data dirs:**
  - NVIDIA: `%USERPROFILE%\.tts-robrun\rust-data` (unchanged);
  - AMD: `%USERPROFILE%\.tts-robrun\amd-data`, rebuilt in Task 1.
  - Claude never writes to `%LOCALAPPDATA%`: its writes there are virtualized and invisible to the owner.
- **Pinned values:**
  - **`onnxruntime-directml` 1.24.4 wheel:**
    - path `88/ea/33814eb0ec96775eda4c1d30b0d86e91d7d2cd0d84c66d3915aef0e06fa3/onnxruntime_directml-1.24.4-cp312-cp312-win_amd64.whl`;
    - size 25 111 930, sha256 `f2ecb68b7b7b259d2ef3112ae760149f9b5a1e7c0fbb73d539da6250a648a614`;
    - unpacked 39 661 184 bytes: `onnxruntime.dll` 21 111 832 + `DirectML.dll` 18 527 776 + `onnxruntime_providers_shared.dll` 21 576.
  - **Rewritten Kokoro `kokoro-v1.0-dml.onnx`:**
    - size 325 560 236, sha256 `6b5ed4ab76dd2822451c7cda8c76619f4d85fd0f8f0cd4fb0fc40579ceec50b5`;
    - URL `https://github.com/anluuu/robrun-translator/releases/download/modelos-amd-v1/kokoro-v1.0-dml.onnx`.
- **Fixed copy (PT-BR):**
  - `NOT_NVIDIA` = `Sua placa é {name}. Use o instalador AMD do tradutor.` (Block, link `Releases`).
  - `NO_GPU` = `Não encontrei uma placa de vídeo.` (Block).
  - `NO_VULKAN` = `A placa não tem Vulkan: atualize o driver da placa de vídeo.` (Block, link `AmdDrivers`).
  - `NVIDIA_ON_AMD_BUILD` = `Sua placa é NVIDIA: o instalador NVIDIA deixa a voz mais rápida.` (Warn, link `Releases`).
  - `INTEL_UNTESTED` = `Placas Intel não foram testadas.` (Warn).
  - `CPU_VOICE` = `A voz está rodando no processador: pode sair mais devagar.` (window warning).
- **Links added to `LinkTarget`:**
  - `Releases` → `https://github.com/anluuu/robrun-translator/releases`;
  - `AmdDrivers` → `https://www.amd.com/en/support/download/drivers.html`.

## Review Focus

1. **PC with two GPUs (integrated + dedicated):** DirectML and Whisper must run on the dedicated card, the one with the most memory. The adapter pick is pinned by `best_adapter_picks_most_vram_skipping_software` (Task 3). DirectML gets that adapter's DXGI index (Task 4). ggml-vulkan uses dedicated GPUs first by default.
2. **NVIDIA build installed earlier, AMD build installed over it:** the AMD items must count as missing. `onnxruntime.dll` must be downloaded again, and the NVIDIA Kokoro must stay untouched. Test: `amd_items_missing_after_an_nvidia_install` (Task 2).
3. **DirectML opens but fails on the first real run:** the voice must fall back to the CPU instead of going silent. Test: `probe_failure_falls_back_to_cpu` (Task 4).
4. **PC whose only adapter is "Microsoft Basic Render Driver"** (no driver, remote session): both builds say `NO_GPU`, never crash. Test: `only_software_adapter_is_no_gpu` (Task 3).
5. **AMD card with a driver too old to ship Vulkan:** block with the driver link. Test: `amd_without_vulkan_blocks_with_driver_link` (Task 3).

---

### Task 1: Build flavors (`nvidia` / `amd`)

**Files:**
- Create: `crates/engine/src/gpu.rs`
- Modify:
  - `crates/engine/Cargo.toml`, `crates/engine/src/lib.rs`;
  - `crates/engine/build.rs`, `crates/engine/src/runtime.rs`;
  - `app/src-tauri/Cargo.toml`, `app/src-tauri/build.rs`;
  - `scripts/rust-env.ps1`, `scripts/test-engine.ps1`.

**Interfaces:**
- Produces:
  - `rrt_engine::gpu::{Gpu, GPU}`: `pub enum Gpu { Nvidia, Amd }`, `pub const GPU: Gpu`;
  - `runtime::required_dlls(gpu: Gpu) -> &'static [&'static str]`;
  - script switches `rust-env.ps1 -Amd` and `test-engine.ps1 -Amd`.

- [ ] **Step 1: Write the failing tests** in `gpu.rs` and `runtime.rs`:

```rust
#[test]
fn flavor_matches_the_feature() {
    #[cfg(feature = "nvidia")]
    assert_eq!(GPU, Gpu::Nvidia);
    #[cfg(feature = "amd")]
    assert_eq!(GPU, Gpu::Amd);
}

#[test]
fn each_flavor_requires_its_own_dlls() {
    assert_eq!(required_dlls(Gpu::Nvidia), ["onnxruntime.dll", "cublas64_12.dll", "cudnn64_9.dll"]);
    assert_eq!(required_dlls(Gpu::Amd), ["onnxruntime.dll"]);
}
```

- [ ] **Step 2: Run, expect a compile failure** (`gpu` module missing). Command: `scripts/test-engine.ps1`.

- [ ] **Step 3: Implement.**
  - **Engine `Cargo.toml`:**
    - drop the GPU features from the `whisper-rs` and `ort` lines;
    - add `[features] default = ["nvidia"]`, `nvidia = ["whisper-rs/cuda", "ort/cuda"]`, `amd = ["whisper-rs/vulkan", "ort/directml"]`;
    - add `Win32_Graphics_Dxgi` to the `windows` features (used in Task 3).
  - **`lib.rs`:**
    - `pub mod gpu;`;
    - `compile_error!` when both features or neither are on.
  - **`runtime.rs`:** `prepare_runtime` checks `required_dlls(GPU)`.
  - **`build.rs` files (engine and app):**
    - emit the `/DELAYLOAD:cublas64_12.dll`, `delayimp` and `/IGNORE:4199` lines only when `CARGO_FEATURE_NVIDIA` is set;
    - the app crate has its own `nvidia` (default) and `amd` features forwarding to `rrt-engine/<same>`, with `rrt-engine` taking `default-features = false`.
  - **`rust-env.ps1 -Amd`:**
    - sets `VULKAN_SDK` and prepends its `Bin` to PATH;
    - `CARGO_TARGET_DIR=$env:USERPROFILE\rvk`, `RRT_DATA_DIR=$env:USERPROFILE\.tts-robrun\amd-data`;
    - `$env:RRT_CARGO_FLAGS = "--no-default-features --features amd"`;
    - without `-Amd`, the script is unchanged and clears `RRT_CARGO_FLAGS`.
  - **`test-engine.ps1 -Amd`:** dot-sources `rust-env.ps1 -Amd` and splits `RRT_CARGO_FLAGS` into the cargo args.

- [ ] **Step 4: Rebuild `amd-data` as a real dev dir:**
  - models hard-linked from `rust-data`;
  - `runtime\` with only the three 1.24.4 DLLs from `%USERPROFILE%\.tts-robrun\downloads-amd\ort-dml24\onnxruntime\capi`;
  - `models\kokoro\kokoro-v1.0-dml.onnx` hard-linked to `downloads-amd\patched\kokoro-v1.0-dml.onnx`;
  - `espeak` and the `.toml` files as in `trim-data`.

  Remove the old spike files first. Delete a hard link only with `Remove-Item` on the link; never write through it.

- [ ] **Step 5: Run both flavors.**
  - `scripts/test-engine.ps1`: Expected the previous engine count + 2, `0 failed`.
  - `scripts/test-engine.ps1 -Amd`: Expected same count, `0 failed`. The first build is slow: whisper.cpp with Vulkan shaders.

- [ ] **Step 6: Commit** `feat(engine): nvidia and amd build flavors`.

### Task 2: Rewritten Kokoro and the AMD download list

**Files:**
- Create:
  - `scripts/patch-kokoro-dml.py` (from `spike/amd:scripts/spike-amd/patch_kokoro.py`, comments in English, the `ml_dtypes` stub kept and explained);
  - `scripts/compare-kokoro.py` (from `compare_kokoro.py`).
- Modify:
  - `crates/engine/src/paths.rs` (`kokoro_model`);
  - `crates/engine/src/setup/manifest.rs`;
  - `crates/engine/src/tts.rs` (ignored equality test).

**Interfaces:**
- Consumes: `gpu::{Gpu, GPU}` (Task 1).
- Produces:
  - `manifest::items_for(gpu: Gpu) -> Vec<Item>`, with `items()` = `items_for(GPU)`;
  - `DataDir::kokoro_model_for(gpu: Gpu) -> PathBuf`, with `kokoro_model()` = `kokoro_model_for(GPU)`.

- [ ] **Step 1: Regenerate the model with the repo script and check it.**
  - Run `venv\Scripts\python.exe -I scripts\patch-kokoro-dml.py <rust-data kokoro-v1.0.onnx> <scratch>\kokoro-v1.0-dml.onnx`.
    Expected: `patched 3 node(s)`, and size and sha256 equal to the pinned ones.
  - Then run `compare-kokoro.py original patched`. Expected: `max |diff|: 0.0`.
  - If the hash differs, ledger a ruling and pin the new value. The release in Task 6 publishes whatever this step pins.

- [ ] **Step 2: Write the failing tests** in `manifest.rs` and `paths.rs`:

```rust
#[test]
fn amd_items_are_the_pinned_ones() {
    let all = items_for(Gpu::Amd);
    assert_eq!(ids(&all), ["whisper", "vad", "kokoro-dml", "voices", "onnxruntime-dml"]);
    let k = all.iter().find(|i| i.id == "kokoro-dml").unwrap();
    assert_eq!((k.size, k.sha256.as_str()), (325_560_236, "6b5ed4ab76dd2822451c7cda8c76619f4d85fd0f8f0cd4fb0fc40579ceec50b5"));
    assert_eq!(k.expect, ["models/kokoro/kokoro-v1.0-dml.onnx"]);
    let o = all.iter().find(|i| i.id == "onnxruntime-dml").unwrap();
    assert_eq!(o.unpacked, 39_661_184);
    assert_eq!(o.expect, ["runtime/onnxruntime.dll", "runtime/DirectML.dll", "runtime/onnxruntime_providers_shared.dll"]);
}

#[test]
fn nvidia_items_did_not_change() {
    assert_eq!(ids(&items_for(Gpu::Nvidia)), ["whisper", "vad", "kokoro", "voices", "onnxruntime", "cudnn", "cublas", "cufft"]);
}

#[test]
fn amd_fresh_install_needs_about_2_gb() {
    let need = required_free(&items_for(Gpu::Amd));
    assert!((2 * GIB..3 * GIB).contains(&need), "{need}");
}

#[test]
fn amd_items_missing_after_an_nvidia_install() {
    // An NVIDIA install leaves the AMD Kokoro and runtime missing, the shared models installed.
    // Setup: for each item of items_for(Gpu::Nvidia), put() each `expect` file (any small size) and
    // record_installed(root, &item.id, &[(rel, size), ...]) with those same sizes.
    assert_eq!(ids(&missing(root, &items_for(Gpu::Amd))), ["kokoro-dml", "onnxruntime-dml"]);
}

#[test]
fn kokoro_path_depends_on_the_flavor() {
    let d = DataDir { root: "C:/d".into() };
    assert!(d.kokoro_model_for(Gpu::Nvidia).ends_with("models/kokoro/kokoro-v1.0.onnx"));
    assert!(d.kokoro_model_for(Gpu::Amd).ends_with("models/kokoro/kokoro-v1.0-dml.onnx"));
}
```

  The `nvidia_items_did_not_change` test replaces the existing `ids` assertion in `items_are_the_pinned_ones`.

- [ ] **Step 3: Run.** Expect FAIL (`items_for`, `kokoro_model_for` undefined).

- [ ] **Step 4: Implement.**
  - **`items_for`:** the NVIDIA list unchanged; the AMD list from the pinned values.
    - `kokoro-dml` is a `file` item from the Release URL.
    - `onnxruntime-dml` is a `wheel` item with `dir = "onnxruntime/capi"` and `only`/`expect` = the three DLLs.
  - **`kokoro_model_for`** returns the right path per flavor.
  - **Ignored test `patched_kokoro_matches_the_original_on_cpu`** in `tts.rs`, under `#[cfg(feature = "amd")]`:
    - reads `RRT_DATA_DIR`, opens both models on the CPU EP;
    - runs fixed `tokens = [0, 50..90, 0]`, `style` = the first row of `am_michael`, `speed = 1.0`;
    - asserts max abs diff `== 0.0`.
    - It needs the original model linked into `amd-data`: add that link in this step.

- [ ] **Step 5: Run** `scripts/test-engine.ps1` and `scripts/test-engine.ps1 -Amd`. Expected `0 failed` in both. Then, with the owner's OK, run the ignored test: `test-engine.ps1 -Amd -Gpu`. It must pass.

- [ ] **Step 6: Commit** `feat(engine): AMD download list and the DirectML-ready Kokoro`.

### Task 3: PC check through DXGI, for both flavors

**Files:**
- Modify:
  - `crates/engine/src/setup/pc.rs`, `crates/engine/src/setup/links.rs`;
  - `app/src-tauri/src/setup_host.rs` (`setup_check_pc` call).

**Interfaces:**
- Consumes: `gpu::Gpu` (Task 1).
- Produces:
  - `pub enum Vendor { Nvidia, Amd, Intel, Other }` with `Vendor::from_id(u32)`;
  - `pub struct Adapter { pub index: u32, pub name: String, pub vram_mb: u64, pub vendor: Vendor, pub software: bool }`;
  - `pub fn query_adapters() -> Vec<Adapter>`;
  - `pub fn vulkan_present() -> bool`;
  - `pub fn best_adapter(adapters: &[Adapter]) -> Option<&Adapter>`;
  - `pub fn check_pc(gpu: Gpu, nvidia: &Result<NvidiaInfo, String>, adapters: &[Adapter], vulkan: bool, free: u64, required: u64) -> PcReport`;
  - `pc::Link` and `LinkTarget` gain `Releases` and `AmdDrivers`.

- [ ] **Step 1: Write the failing tests.** Adapters are built by hand: `adapter(index, name, vram_mb, vendor)`, plus a software one.

```rust
#[test] fn nvidia_build_on_amd_points_to_the_amd_installer() {
    // NVIDIA build, nvml Err, adapters = [RX 6600 8 GB]
    // -> blocked, one line: "Sua placa é AMD Radeon RX 6600. Use o instalador AMD do tradutor.", link Some(Releases)
}
#[test] fn only_software_adapter_is_no_gpu() {
    // both flavors, adapters = [software "Microsoft Basic Render Driver"] -> blocked, "Não encontrei uma placa de vídeo."
}
#[test] fn amd_build_on_amd_passes() {
    // AMD build, [RX 6600 8 GB], vulkan true, enough space -> not blocked, first line "Placa AMD Radeon RX 6600 · 8 GB" Ok
}
#[test] fn amd_without_vulkan_blocks_with_driver_link() {
    // AMD build, [RX 6600], vulkan false -> blocked, a line with NO_VULKAN text and link Some(AmdDrivers)
}
#[test] fn amd_build_on_nvidia_only_warns() {
    // AMD build, [RTX 4060 8 GB], vulkan true -> not blocked, a Warn line NVIDIA_ON_AMD_BUILD with link Some(Releases)
}
#[test] fn amd_build_on_intel_warns_untested() { /* Warn INTEL_UNTESTED, not blocked */ }
#[test] fn amd_small_vram_only_warns() { /* 4 GB AMD -> Warn "(o jogo pode ficar mais pesado)", not blocked */ }
#[test] fn best_adapter_picks_most_vram_skipping_software() {
    // [Intel UHD 128 MB (index 0), software 0 MB (1), RX 6600 8176 MB (2)] -> Some(index 2)
}
#[test] fn vendor_ids_map() {
    assert_eq!(Vendor::from_id(0x10DE), Vendor::Nvidia);
    assert_eq!(Vendor::from_id(0x1002), Vendor::Amd);
    assert_eq!(Vendor::from_id(0x8086), Vendor::Intel);
    assert_eq!(Vendor::from_id(0x1414), Vendor::Other);
}
#[test] #[ignore] fn dxgi_sees_this_pc() {
    // the owner's PC: best_adapter is an NVIDIA with > 6000 MB; vulkan_present() is true
}
```

  Also:
  - Update `no_nvidia_blocks_with_the_amd_message`: NVIDIA build, nvml Err, AMD adapter. It expects the `NOT_NVIDIA` text.
  - Every existing NVIDIA test calls the new signature with `Gpu::Nvidia` and one NVIDIA adapter. Their expectations stay the same.
  - In `links.rs`, assert both new targets' URLs.

- [ ] **Step 2: Run** `scripts/test-engine.ps1`. Expect a compile failure (new signature).

- [ ] **Step 3: Implement.**
  - **`query_adapters`:**
    - `CreateDXGIFactory1::<IDXGIFactory1>()` then `EnumAdapters1(i)` until `DXGI_ERROR_NOT_FOUND`;
    - from `GetDesc1()`: `Description` (UTF-16 up to NUL), `DedicatedVideoMemory / 1 MiB`, `VendorId`, `Flags & DXGI_ADAPTER_FLAG_SOFTWARE`;
    - a DXGI error returns an empty list.
  - **`vulkan_present`:** loads `vulkan-1.dll` with `libloading` and drops it.
  - **`check_pc`:**
    - NVIDIA build: today's verdict when nvml is Ok. When nvml is Err: `NOT_NVIDIA` naming the best non-software adapter, or `NO_GPU` if there is none.
    - AMD build:
      - `NO_GPU` if no best adapter, else the card line (Ok/Warn by 6000 MB as today);
      - `NVIDIA_ON_AMD_BUILD` or `INTEL_UNTESTED` by vendor;
      - `NO_VULKAN` if `!vulkan`.
    - The space line as today, in both builds.
  - **`setup_check_pc`** passes `GPU`, `query_nvidia()` (NVIDIA build only; the AMD build passes `Err`), `query_adapters()`, `vulkan_present()`.

- [ ] **Step 4: Run** both flavors and `cargo test -p rrt-app`. Expected `0 failed`. With the owner's OK, run `dxgi_sees_this_pc` with `--ignored`.

- [ ] **Step 5: Commit** `feat(setup): PC check reads the card through DXGI and names the right installer`.

### Task 4: Kokoro on DirectML with the CPU as fallback

**Files:**
- Modify:
  - `crates/engine/src/tts.rs`;
  - `app/src-tauri/src/engine_host.rs` (`start`: warning, adapter index).

**Interfaces:**
- Consumes: `gpu::GPU`, `pc::{query_adapters, best_adapter}` (Task 3), `kokoro_model()` (Task 2).
- Produces:
  - `pub enum TtsProvider { Cuda, DirectMl, Cpu }`;
  - `Tts::load(dir: &DataDir, adapter: Option<u32>) -> Result<Tts, EngineError>`. The NVIDIA build ignores `adapter`; the AMD build passes it to `DirectML::with_device_id`.
  - `Tts::provider(&self) -> TtsProvider`;
  - `pub fn open_with_fallback<T>(primary: impl FnOnce() -> Result<T, EngineError>, fallback: impl FnOnce() -> Result<T, EngineError>) -> Result<(T, bool), EngineError>`. The `bool` is true when the fallback was used.
  - `pub fn provider_warning(p: TtsProvider) -> Option<&'static str>`, returning `Some(CPU_VOICE)` only for `Cpu`.

- [ ] **Step 1: Write the failing tests** (pure, in `tts.rs`):

```rust
#[test] fn primary_kept_when_it_works() {
    let (v, fell_back) = open_with_fallback(|| Ok(1), || Ok(2)).unwrap();
    assert_eq!((v, fell_back), (1, false));
}
#[test] fn probe_failure_falls_back_to_cpu() {
    // primary = "session opened, probe run failed" -> Err(Model("probe"))
    let (v, fell_back) = open_with_fallback(|| Err(EngineError::Model("probe".into())), || Ok(2)).unwrap();
    assert_eq!((v, fell_back), (2, true));
}
#[test] fn both_failing_reports_both() {
    let e = open_with_fallback::<()>(|| Err(EngineError::Runtime("dml".into())), || Err(EngineError::Model("cpu".into()))).unwrap_err().to_string();
    assert!(e.contains("dml") && e.contains("cpu"), "{e}");
}
#[test] fn only_the_cpu_voice_warns() {
    assert_eq!(provider_warning(TtsProvider::Cpu), Some("A voz está rodando no processador: pode sair mais devagar."));
    assert_eq!(provider_warning(TtsProvider::DirectMl), None);
    assert_eq!(provider_warning(TtsProvider::Cuda), None);
}
```

- [ ] **Step 2: Run.** Expect a compile failure.

- [ ] **Step 3: Implement** in `Tts::load`.
  - **NVIDIA build:** exactly today's CUDA session.
  - **AMD build:** `open_with_fallback`.
    - **Primary:**
      - a session with `with_memory_pattern(false)`, `with_parallel_execution(false)`, DirectML `with_device_id(adapter)` and `error_on_failure`;
      - then one probe `session.run` with tokens `[0, 50, 0]`, a zero style and speed 1.0, mapped to `EngineError::Model`.
    - **Fallback:** the same model with no execution provider (CPU).
  - **`start()` in `engine_host.rs`:**
    - passes `best_adapter(&query_adapters()).map(|a| a.index)` (AMD build; `None` on NVIDIA);
    - pushes `provider_warning(tts.provider())` into the warnings it already sends after `Ready`.

- [ ] **Step 4: Run** both flavors + `cargo test -p rrt-app`. Expected `0 failed`.

  Then, with the owner's OK and Rob Run closed, run the benchmark twice:
  - `cargo run -p rrt-engine --release --bin benchmark` (NVIDIA);
  - the same with `RRT_CARGO_FLAGS` (AMD, `amd-data`).

  Expected:
  - NVIDIA within noise of `2026-12-07-spike-amd.md`'s CUDA row (now with the game closed: also meets ≤500/550/900);
  - the AMD run completes, with numbers recorded.
  - The benchmark reads `kokoro_model()` and calls `Tts::load(&dir, adapter)`, so update its call.

- [ ] **Step 5: Commit** `feat(tts): Kokoro on DirectML for the AMD build, CPU as fallback`.

### Task 5: The AMD installer and v0.2.0

**Files:**
- Create: `app/src-tauri/tauri.installer.amd.conf.json`
- Modify:
  - `scripts/build-installer.ps1`;
  - `Cargo.toml` (workspace `version = "0.2.0"`), `app/src-tauri/tauri.conf.json` (`"version": "0.2.0"`).

**Interfaces:**
- Consumes: the `amd` features (Task 1).
- Produces: `build-installer.ps1 [-Gpu nvidia|amd]` (default `nvidia`), writing
  - `Tradutor Rob Run_0.2.0_x64-NVIDIA-setup.exe`;
  - `Tradutor Rob Run_0.2.0_x64-AMD-setup.exe`.

- [ ] **Step 1: Implement.**
  - **The AMD config:** a copy of `tauri.installer.conf.json` without the `cudart64_12.dll` resource.
  - **`-Gpu amd`:**
    - dot-sources `rust-env.ps1 -Amd`, then overrides `CARGO_TARGET_DIR=$env:USERPROFILE\rvk-dist`; it is 12 characters longer than `rvk`, so check the build stays under 260;
    - does not copy cudart into `bundle-extra`;
    - runs `cargo tauri build --bundles nsis --config tauri.installer.amd.conf.json -- --no-default-features --features amd`;
    - if the Tauri CLI does not forward those flags to cargo, ledger a ruling and use `--features amd` with a `default = []` app crate plus an explicit `--features nvidia` on the NVIDIA path.
  - **NVIDIA path:** unchanged; `CUDAARCHS` stays `75;86;89;120`.
  - **Both paths:** rename the produced `*-setup.exe` to the flavor name, print path and size.

- [ ] **Step 2: Build both.**
  - Expected: both exit 0.
  - The AMD exe under `rvk-dist\release\` imports `vulkan-1.dll` and nothing named `cudart*`/`cublas*`. Check with `dumpbin /dependents` and `/imports`.
  - The NVIDIA exe's imports match today's.

- [ ] **Step 3: Commit** `feat: AMD installer next to the NVIDIA one, version 0.2.0`.

### Task 6: End to end on the owner's PC, docs (owner's OK for each step that downloads, launches or publishes)

**Files:**
- Modify:
  - `docs/amigos/como-instalar.md`, `README.md`;
  - `app/src-tauri/licenses/THIRD-PARTY.txt`;
  - `docs/superpowers/specs/2026-12-03-tradutor-rust-design.md` (the non-goal line);
  - `docs/superpowers/benchmarks/2026-12-07-spike-amd.md`.

- [ ] **Step 1: Publish the model (owner's OK; public).** Upload `kokoro-v1.0-dml.onnx` with `gh release create modelos-amd-v1 --prerelease`. The notes, in PT-BR, say:
  - it is Kokoro v1.0 (Apache-2.0) with 3 operations rewritten for DirectML, same output;
  - generated by `scripts/patch-kokoro-dml.py`;
  - its sha256.

  Then download it back and check the size and sha256 against the pinned ones.

- [ ] **Step 2: The owner installs the AMD installer on the 4060** (spec §9 acceptance 3; owner's OK; real download).
  - Claude never runs installers: its `%LOCALAPPDATA%` writes are virtualized.
  - The owner runs `Tradutor Rob Run_0.2.0_x64-AMD-setup.exe` and walks the 5 screens.
  - Expected:
    - screen 1 shows `NVIDIA_ON_AMD_BUILD` as a warning, not a block;
    - the download lists only `kokoro-dml` and `onnxruntime-dml` if the NVIDIA build's models are already in `%LOCALAPPDATA%\RobRunTranslator`, or all 5 AMD items on a clean data dir; either way it completes;
    - the test phrase plays on the headset;
    - the next launch opens straight to the main window.
  - Then the owner reinstalls `NVIDIA-setup.exe`. Expected: a repair screen downloads the NVIDIA `onnxruntime` again (same file name, other size), and the app works as before.

- [ ] **Step 3: Docs.**
  - **`como-instalar.md`:** a "Qual instalador?" section: NVIDIA → `NVIDIA-setup.exe`; AMD → `AMD-setup.exe`, with the voice "um pouco mais lenta que na NVIDIA"; Intel not tested. Requirements by card; AMD needs ~2 GB free.
  - **README:** the same in one paragraph.
  - **`THIRD-PARTY.txt`:** ONNX Runtime DirectML (MIT), DirectML.dll (Microsoft DirectML license, redistributable), the modified Kokoro (Apache-2.0, "modificado").
  - **Spec mãe:** the "Placas AMD/Intel..." non-goal becomes "Placas Intel (a versão AMD deve rodar nelas, mas não foi testada) e modo só no processador."
  - **Benchmark doc:** a "Stage 6 builds" section with the two Task 4 rows.

- [ ] **Step 4: Run** both flavors' tests and `cargo test -p rrt-app` one last time; then commit `docs: AMD installer for friends`.

### Task 7: Release v0.2.0 and the friend (owner's OK; public)

- [ ] **Step 1:**
  - Push `main`.
  - Run `gh release create v0.2.0` with both installers. The notes, in PT-BR, say which one to download, and mention the soundboard fix and that AMD is new.
  - Check that both assets' sizes match the local files.
- [ ] **Step 2:** the owner sends the AMD link to the RX 6600 friend.
  - His result goes into the benchmark doc: screen 5's test time, plus the earlier `resultado.txt`.
  - If his numbers show the CPU faster than DirectML on his card, ledger it. Making the CPU the AMD default is a follow-up decision for the owner (spec §5.2), not part of this plan.
