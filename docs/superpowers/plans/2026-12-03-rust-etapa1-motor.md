# Rust Stage 1 (Engine Parity) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust app that does what the Python v0.1 does in mode 1. Hold T with Rob Run focused, speak Portuguese, and English comes out on the CABLE and quietly on the headset. It must meet the spec's §9 latency targets, and a minimal always-on-top Tauri window shows the state.

**Architecture:**
- **`rrt-engine` library:** a Cargo workspace crate holding the whole engine:
  - settings and glossary;
  - text rules;
  - talk key and game focus;
  - Whisper ASR (whisper.cpp, CUDA);
  - Kokoro TTS (ort, CUDA, plus espeak-ng);
  - WASAPI audio I/O;
  - the pipeline worker.
- **Testing:** the pipeline depends on traits, so it is tested with fakes. GPU and runtime-DLL tests are `#[ignore]`d and run with `--ignored`.
- **`rrt-app`:** a thin Tauri 2 shell that wires the engine to one small window.
- **Runtime files:** models and DLLs live in a data dir. In stage 1 a dev script fills it from the existing Python install (no first-run download yet; that is stage 5).

**Tech Stack:**
- Rust stable (1.100), edition 2024.
- `whisper-rs` 0.16 (feature `cuda`).
- `ort` 2.0.0-rc.15 (`load-dynamic`, `cuda`).
- `libloading`, `zip`, `cpal` (WASAPI), `rubato`, `ringbuf`, `windows` (Win32 APIs), `serde` + `toml`, `thiserror`.
- `tauri` 2, with plain HTML/JS UI and no Node.

**Spec:** `docs/superpowers/specs/2026-12-03-tradutor-rust-design.md` (stage 1 = §11 "Motor equivalente ao Python"). The spike code at `%USERPROFILE%\.tts-robrun\spike-rust\src\` (`espeak.rs`, `voices.rs`, `main.rs`) is proven working: port it, don't reinvent it.

## Global Constraints

**Code**
- Code, identifiers, comments and commit messages in English. UI text in Brazilian Portuguese.
- Never send keys or mouse input (no `SendInput`), never open a handle to the game process, and never suppress keys. Keys are read with `GetAsyncKeyState` polling. Focus is read with `GetForegroundWindow` + `GetWindowThreadProcessId` + a Toolhelp snapshot.
- Nothing reaches the CABLE except translated speech triggered by holding T with the game focused.

**Hardware and models**
- Windows 10/11 x64 with an NVIDIA GPU (CUDA 12 runtime).
- Whisper: `ggml-medium-q8_0`, task translate, language `pt`, greedy (best_of 1), no context, no timestamps, initial prompt = glossary hint, Silero VAD on.
- Kokoro v1.0 ONNX via ort with CUDA:
  - arena `SameAsRequested`;
  - conv algo search `Default`;
  - conv max workspace off;
  - voice `am_michael`, speed 1.0, 24 kHz.

**Pipeline values**
- Release tail 200 ms.
- Minimum speech 0.4 s.
- Maximum recording 20 s (the rest is dropped).
- No-speech threshold 0.6.
- Suspicious-word threshold 0.3.
- CABLE volume 1.0, headset volume 0.3.
- The headset may never be the CABLE.

**Files and build**
- Data dir: `%LOCALAPPDATA%\RobRunTranslator\`, overridable with env `RRT_DATA_DIR`. Dev uses `%USERPROFILE%\.tts-robrun\rust-data`, because Claude's own process sees a virtualized `%LOCALAPPDATA%`.
- Cargo build output goes outside OneDrive: `CARGO_TARGET_DIR=%USERPROFILE%\.tts-robrun\target`.
- Work on branch `rust-engine`. The Python code in `src/` stays untouched and working.

**§9 latency targets** (median of 5, fixtures `tests/fixtures/pt_{curta,media,longa}.wav`, time to first chunk synthesized)
- curta ≤ 500 ms
- media ≤ 550 ms
- longa ≤ 900 ms
- VRAM delta ≤ 2000 MB

## Review Focus

1. **Windows default output is the CABLE.** Resolving the headset with an empty query must not pick the CABLE; it must fail with a clear message. (Test in Task 6.)
2. **The game loses focus while T is held** (Alt+Tab mid-sentence). Recording must end and be processed as a normal release, not stay stuck. (Test in Task 3.)
3. **Whisper returns a long sentence with no punctuation.** The first chunk must be cut near 8 words so speech starts early. (Test in Task 2.)
4. **The headset device fails or vanishes.** Speech keeps going to the CABLE and a warning is shown; the CABLE is never silenced by a headset error. (Test in Task 6.)
5. **T pressed on silence or noise.** VAD yields nothing, or a Whisper hallucination like "Thanks for watching." This must end as "ignorado", never spoken in the game. (Test in Task 7.)

---

### Task 1: Workspace, dev environment, data dir, settings and glossary

**Files:**
- Create: `Cargo.toml` (workspace: members `crates/engine`, `app/src-tauri`; `resolver = "3"`)
- Create: `crates/engine/Cargo.toml` (package `rrt-engine`, edition 2024)
- Create: `crates/engine/src/lib.rs`, `crates/engine/src/paths.rs`, `crates/engine/src/settings.rs`, `crates/engine/src/glossary.rs`, `crates/engine/src/error.rs`
- Create: `scripts/rust-env.ps1`, `scripts/rust-dev-setup.ps1`, `iniciar-rust.bat`
- Modify: `.gitignore` (add `/target/`)
- Test: unit tests inside `settings.rs` and `glossary.rs` (`#[cfg(test)]`)

**Interfaces:**
- Produces:
  - `pub struct DataDir { pub root: PathBuf }`
    - `DataDir::resolve() -> DataDir`: `RRT_DATA_DIR` env, else `%LOCALAPPDATA%\RobRunTranslator`.
    - `fn whisper_model(&self) -> PathBuf`: `models/whisper/ggml-medium-q8_0.bin`.
    - `fn vad_model(&self) -> PathBuf`: `models/whisper/ggml-silero-v5.1.2.bin`.
    - `fn kokoro_model(&self) -> PathBuf`: `models/kokoro/kokoro-v1.0.onnx`.
    - `fn kokoro_voices(&self) -> PathBuf`: `models/kokoro/voices-v1.0.bin`.
    - `fn kokoro_vocab(&self) -> PathBuf`: `models/kokoro/vocab.json`.
    - `fn runtime_dir(&self) -> PathBuf`: `runtime/`.
    - `fn espeak_dll(&self) -> PathBuf`: `espeak/espeak-ng.dll`.
    - `fn espeak_data_parent(&self) -> PathBuf`: `espeak/`.
    - `fn settings_file(&self) -> PathBuf`: `settings.toml`.
    - `fn glossary_file(&self) -> PathBuf`: `glossary.toml`.
  - `pub struct Settings` with `Default`, `serde` `Deserialize`/`Serialize`, `#[serde(default)]`. Fields and defaults:
    - `talk_key: String = "T"`
    - `only_when_game_focused: bool = true`
    - `game_process: String = "ROB RUN.exe"`
    - `mic: String = ""`, `cable: String = "CABLE Input"`, `headset: String = ""`
    - `cable_volume: f32 = 1.0`, `headset_volume: f32 = 0.3`
    - `min_speech_s: f32 = 0.4`, `max_speech_s: f32 = 20.0`, `no_speech_threshold: f32 = 0.6`
    - `voice: String = "am_michael"`, `speed: f32 = 1.0`
  - `Settings::load(path: &Path) -> Result<Settings, EngineError>`: a missing file gives `Default`; an invalid value gives `EngineError::Settings(String)` with a Portuguese message.
  - `pub struct Glossary { pub terms: Vec<(String, String)> }`
    - `Glossary::load(path: &Path) -> Result<Glossary, EngineError>`: reads table `[termos]` (same format as `glossario.toml`); a missing file gives empty.
    - `fn hint(&self) -> Option<String>`
  - `pub enum EngineError` (thiserror), with variants `Settings(String)`, `Glossary(String)`, `Model(String)`, `Device(String)`, `Audio(String)`, `Runtime(String)`. Messages in Portuguese, user-facing.

- [ ] **Step 1: Create the branch and the env script**

  Create branch `rust-engine`. Write `scripts/rust-env.ps1`, meant to be dot-sourced (`. .\scripts\rust-env.ps1`). It sets:
  - `PATH` += `%USERPROFILE%\.cargo\bin`, `C:\Program Files\CMake\bin`, `C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.9\bin`;
  - `CUDA_PATH` and `CUDA_PATH_V12_9` = `C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.9`;
  - `LIBCLANG_PATH=C:\Program Files\LLVM\bin`;
  - `CUDAARCHS=89` (dev only; stage 5 builds `75;86;89;120`);
  - `CARGO_TARGET_DIR=%USERPROFILE%\.tts-robrun\target`;
  - `RRT_DATA_DIR=%USERPROFILE%\.tts-robrun\rust-data`.

- [ ] **Step 2: Write `scripts/rust-dev-setup.ps1` and run it**

  The script fills `$env:RRT_DATA_DIR` from the existing install, with no internet except the VAD model:
  - `models/whisper/ggml-medium-q8_0.bin` ← `%USERPROFILE%\.tts-robrun\modelos\whisper-ggml\`
  - `models/kokoro/{kokoro-v1.0.onnx,voices-v1.0.bin}` ← `...\modelos\kokoro\`
  - `models/kokoro/vocab.json` ← `...\spike-rust\vocab.json`
  - `runtime/` ← all DLLs from:
    - `venv\Lib\site-packages\onnxruntime\capi\`;
    - every `venv\Lib\site-packages\nvidia\*\bin\`;
    - finally `cudart64_12.dll`, `cublas64_12.dll`, `cublasLt64_12.dll` from the CUDA 12.9 toolkit `bin`, overwriting the others (whisper.cpp was built against 12.9).
  - `espeak/` ← `venv\Lib\site-packages\espeakng_loader\` (`espeak-ng.dll` + `espeak-ng-data\`)
  - `glossary.toml` ← repo `glossario.toml`
  - `settings.toml`, written once:
    ```toml
    mic = "fifine"
    cable = "CABLE Input"
    headset = "HyperX"
    ```
  - `models/whisper/ggml-silero-v5.1.2.bin`, downloaded with `curl.exe -L --fail` from `https://huggingface.co/ggml-org/whisper-vad/resolve/main/ggml-silero-v5.1.2.bin`, skipped if present. If that file name 404s, list the repo and take the newest `ggml-silero-*.bin`, then update `DataDir::vad_model` to match.

  Use `Copy-Item` only when the target is missing or older; the script must be safe to re-run.

  Run: `. .\scripts\rust-env.ps1; .\scripts\rust-dev-setup.ps1`
  Expected: it ends printing `rust-data pronto`, and `runtime\onnxruntime.dll`, `runtime\cudnn64_9.dll`, `runtime\cublas64_12.dll` exist.

- [ ] **Step 3: Write the failing tests**

  ```rust
  // settings.rs
  #[test] fn missing_file_gives_defaults() {
      let s = Settings::load(Path::new("Z:/nope/settings.toml")).unwrap();
      assert_eq!(s.talk_key, "T"); assert_eq!(s.game_process, "ROB RUN.exe");
      assert_eq!(s.headset_volume, 0.3); assert!(s.only_when_game_focused);
  }
  #[test] fn partial_file_keeps_other_defaults() { /* file with only `mic = "fifine"` → mic set, cable == "CABLE Input" */ }
  #[test] fn volume_out_of_range_is_error() { /* headset_volume = 1.5 → Err(EngineError::Settings(_)) */ }
  #[test] fn empty_cable_is_error() { /* cable = "" → Err */ }
  // glossary.rs
  #[test] fn hint_lists_unique_english_terms_in_order() {
      // [termos] "rusha"="push", "rushar"="push", "cura"="heal"
      assert_eq!(g.hint().as_deref(), Some("Gaming callouts: push, heal"));
  }
  #[test] fn empty_glossary_has_no_hint() { assert_eq!(Glossary::default().hint(), None); }
  ```

- [ ] **Step 4: Run them to verify they fail**

  Run: `cargo test -p rrt-engine`
  Expected: compile errors or FAIL (types not defined).

- [ ] **Step 5: Implement `paths.rs`, `settings.rs`, `glossary.rs`, `error.rs`**

  Validation matches Python `config.py`:
  - volumes must be in 0..=1;
  - `cable` must be non-empty;
  - `speed` must be in 0.5..=2.0;
  - `talk_key` must parse as a key (Task 3's `Key::parse`). Until Task 3 lands, accept any non-empty string and add the check in Task 3.

- [ ] **Step 6: Run the tests to verify they pass**

  Run: `cargo test -p rrt-engine`
  Expected: 6 passed.

- [ ] **Step 7: Add `iniciar-rust.bat` and commit**

  `iniciar-rust.bat` (ASCII, CRLF):
  1. `cd /d "%~dp0"`;
  2. `powershell -NoProfile -Command ". .\scripts\rust-env.ps1; & $env:CARGO_TARGET_DIR\release\rrt-app.exe"`;
  3. `pause` on error.

  ```bash
  git add Cargo.toml crates/ scripts/rust-env.ps1 scripts/rust-dev-setup.ps1 iniciar-rust.bat .gitignore
  git commit -m "feat(engine): workspace, data dir, settings and glossary"
  ```

---

### Task 2: Text rules: chunking and discard filters

**Files:**
- Create: `crates/engine/src/text.rs`
- Test: unit tests in `text.rs`

**Interfaces:**
- Produces:
  - `pub fn split_chunks(text: &str) -> Vec<String>`
  - `pub enum DiscardReason { TooShort, Empty, Hallucination, NoSpeech }`, with `serde::Serialize` and `fn label_pt(&self) -> &'static str`:
    - `TooShort` → "fala curta demais"
    - `Empty` → "nada para enviar"
    - `Hallucination` → "ruído"
    - `NoSpeech` → "sem fala"
  - `pub fn discard_reason(text: &str, no_speech_prob: f32, threshold: f32) -> Option<DiscardReason>`

Rules:
- `split_chunks` = Python `dividir_trechos`:
  - split after `.!?;,` when followed by whitespace;
  - merge pieces under 3 words into the next one (or into the previous one when it is the last).
- **New in the spec (§8):** after that, if the first chunk has more than 12 words, cut it at the word boundary closest to word 8. The remainder becomes the second chunk.
- `discard_reason` = Python `filtros.py` verbatim:
  - normalize by lowercasing, removing chars that are not alphanumeric or whitespace, and collapsing spaces;
  - `ALWAYS_DISCARD` = {"thanks for watching", "thank you for watching", "subtitles by the amaraorg community", "legendas pela comunidade amaraorg", "obrigado por assistir"};
  - `SUSPICIOUS` = {"thank you", "thanks", "obrigado", "you", "bye", "tchau"}, discarded when `no_speech_prob >= 0.3`;
  - then `NoSpeech` when `no_speech_prob >= threshold`.

- [ ] **Step 1: Write the failing tests**

  ```rust
  #[test] fn splits_after_punctuation_and_merges_short_pieces() {
      assert_eq!(split_chunks("He's low on health, let's push now on the right"),
                 vec!["He's low on health,", "let's push now on the right"]);
      assert_eq!(split_chunks("Go, go, go!"), vec!["Go, go, go!"]);
  }
  #[test] fn long_unpunctuated_first_chunk_is_cut_near_eight_words() {
      let t = "careful there are two guys hiding behind the big box wait for me to arrive";
      let c = split_chunks(t);
      assert_eq!(c[0].split_whitespace().count(), 8);
      assert_eq!(c.join(" "), t);
  }
  #[test] fn twelve_words_are_not_cut() { /* exactly 12 words, no punctuation → 1 chunk */ }
  #[test] fn hallucinations_and_silence_are_discarded() {
      assert_eq!(discard_reason("Thanks for watching!", 0.0, 0.6), Some(DiscardReason::Hallucination));
      assert_eq!(discard_reason("Thank you.", 0.35, 0.6), Some(DiscardReason::Hallucination));
      assert_eq!(discard_reason("Thank you.", 0.1, 0.6), None);
      assert_eq!(discard_reason("  ...  ", 0.0, 0.6), Some(DiscardReason::Empty));
      assert_eq!(discard_reason("push left", 0.7, 0.6), Some(DiscardReason::NoSpeech));
  }
  ```

- [ ] **Step 2: Run to verify they fail**

  Run: `cargo test -p rrt-engine text::`
  Expected: FAIL (functions not defined).

- [ ] **Step 3: Implement `text.rs`**

- [ ] **Step 4: Run to verify they pass**

  Run: `cargo test -p rrt-engine`
  Expected: all pass.

- [ ] **Step 5: Commit**

  `git commit -am "feat(engine): chunking and discard filters"` (add `text.rs` first).

---

### Task 3: Talk key, key polling and game focus

**Files:**
- Create: `crates/engine/src/keys.rs` (key names, `TalkController`, `KeyPoller`), `crates/engine/src/focus.rs`
- Modify: `crates/engine/src/settings.rs` (validate `talk_key` with `Key::parse`)
- Test: unit tests in `keys.rs`; `#[ignore]` smoke test in `focus.rs`

**Interfaces:**
- Produces:
  - `pub struct Key(pub i32)`: a Windows virtual-key code.
    - `Key::parse(name: &str) -> Option<Key>`, case-insensitive:
      - `A`–`Z`;
      - `F1`–`F12`;
      - `Num0`–`Num9` → `VK_NUMPAD0`–`9`.
  - `pub enum TalkEvent { Pressed, Released(Instant) }`
  - `pub struct TalkController`
    - `TalkController::new() -> Self`
    - `fn update(&mut self, key_down: bool, allowed: bool, now: Instant) -> Option<TalkEvent>`, with these rules:
      - **press while allowed** → `Pressed`;
      - **press while not allowed** → blocked; ignore everything until the key is up;
      - **release** → `Released(now)`;
      - **held, then `allowed` turns false** → `Released(now)`, then blocked until the key is up.
  - `pub struct KeyPoller`
    - `KeyPoller::spawn(key: Key, allowed: impl FnMut() -> bool + Send + 'static, on_event: impl FnMut(TalkEvent) + Send + 'static) -> KeyPoller`
    - Has a thread that polls `GetAsyncKeyState(key) & 0x8000` every 5 ms and feeds `TalkController`.
    - `allowed` is only called while the key is down.
    - `fn stop(self)`
  - `pub struct FocusWatcher`
    - `FocusWatcher::new(process_name: &str) -> Self`
    - `fn game_focused(&mut self) -> bool`: Toolhelp snapshot only when the foreground PID changed since the last call. Compares the exe name case-insensitively. No `OpenProcess`.

- [ ] **Step 1: Write the failing tests**

  ```rust
  #[test] fn press_and_release_while_allowed() {
      let mut c = TalkController::new(); let t = Instant::now();
      assert_eq!(c.update(true, true, t), Some(TalkEvent::Pressed));
      assert_eq!(c.update(true, true, t), None);            // held: no repeat
      assert!(matches!(c.update(false, true, t), Some(TalkEvent::Released(_))));
  }
  #[test] fn press_outside_game_is_ignored_until_key_up() {
      let mut c = TalkController::new(); let t = Instant::now();
      assert_eq!(c.update(true, false, t), None);
      assert_eq!(c.update(true, true, t), None);             // game focused mid-hold: still ignored
      assert_eq!(c.update(false, true, t), None);
      assert_eq!(c.update(true, true, t), Some(TalkEvent::Pressed));
  }
  #[test] fn losing_focus_while_held_releases_and_blocks() {   // Review Focus 2
      let mut c = TalkController::new(); let t = Instant::now();
      c.update(true, true, t);
      assert!(matches!(c.update(true, false, t), Some(TalkEvent::Released(_))));
      assert_eq!(c.update(true, true, t), None);
      assert_eq!(c.update(false, true, t), None);
  }
  #[test] fn parses_key_names() {
      assert_eq!(Key::parse("t"), Some(Key(0x54))); assert_eq!(Key::parse("F6"), Some(Key(0x75)));
      assert_eq!(Key::parse("Num0"), Some(Key(0x60))); assert_eq!(Key::parse("ctrl+t"), None);
  }
  // focus.rs
  #[test] #[ignore = "needs a desktop"] fn focused_process_is_not_some_random_name() {
      assert!(!FocusWatcher::new("definitely-not-running-xyz.exe").game_focused());
  }
  ```

- [ ] **Step 2: Run to verify they fail**

  Run: `cargo test -p rrt-engine keys::`
  Expected: FAIL.

- [ ] **Step 3: Implement `keys.rs` and `focus.rs`**

  Use crate `windows` with features `Win32_UI_Input_KeyboardAndMouse`, `Win32_UI_WindowsAndMessaging`, `Win32_System_Diagnostics_ToolHelp`, `Win32_Foundation`. Then add the `talk_key` validation to `Settings::load`.

- [ ] **Step 4: Run all tests, plus the ignored focus test**

  Run: `cargo test -p rrt-engine; cargo test -p rrt-engine focus -- --ignored`
  Expected: all pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(engine): talk key polling with game-focus gating"`

---

### Task 4: CUDA runtime loading and Whisper ASR

**Files:**
- Create: `crates/engine/src/runtime.rs`, `crates/engine/src/asr.rs`, `crates/engine/src/audio_types.rs`, `crates/engine/build.rs`
- Modify: `crates/engine/Cargo.toml` (`whisper-rs = { version = "0.16", features = ["cuda"] }`, `windows` features `Win32_System_LibraryLoader`)
- Test: `crates/engine/tests/gpu_asr.rs` (`#[ignore = "gpu"]`)

**Interfaces:**
- Produces:
  - `pub struct Audio { pub samples: Vec<f32>, pub rate: u32 }` (mono), with `fn duration_s(&self) -> f32`.
  - `pub fn prepare_runtime(dir: &Path) -> Result<(), EngineError>`. It must be called before `Asr::load` or `Tts::load`. It:
    1. calls `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)` + `AddDllDirectory(dir)`;
    2. prepends `dir` to the process `PATH`, which ONNX Runtime's provider DLLs use;
    3. fails with `EngineError::Runtime` naming the first missing file among `onnxruntime.dll`, `cudart64_12.dll`, `cublas64_12.dll`, `cudnn64_9.dll`.
  - `pub struct AsrResult { pub text: String, pub no_speech_prob: f32 }`
  - `pub struct Asr`
    - `Asr::load(model: &Path, vad_model: &Path) -> Result<Asr, EngineError>`: GPU on, flash attention on. A missing file is `EngineError::Model` with the path.
    - `fn translate(&mut self, audio: &Audio, hint: Option<&str>) -> Result<AsrResult, EngineError>`:
      - requires `audio.rate == 16000`;
      - Global Constraints params, VAD on;
      - `no_speech_prob` = mean over segments (1.0 when there are no segments).
    - `fn warm_up(&mut self) -> Result<(), EngineError>`: 2 s of low noise, twice, **with VAD off**, otherwise VAD drops it and the decoder never runs.

**Delay-load:** `whisper-rs` links `cudart64_12.dll`, `cublas64_12.dll` and `cublasLt64_12.dll` at load time, so the exe would not start unless they are on `PATH` at launch. In `build.rs`, emit for this package's binaries and tests:
- `cargo:rustc-link-arg=/DELAYLOAD:cudart64_12.dll`
- `cargo:rustc-link-arg=/DELAYLOAD:cublas64_12.dll`
- `cargo:rustc-link-arg=/DELAYLOAD:cublasLt64_12.dll`
- `cargo:rustc-link-lib=delayimp`

Task 9 repeats this in the app's `build.rs`. Confirm the DLL list with `dumpbin /dependents` (VS Build Tools) on the test exe; add any other CUDA DLL it shows except `nvcuda.dll`, which is in System32.

- [ ] **Step 1: Write the failing GPU tests**

  ```rust
  // tests/gpu_asr.rs — helper `fixture(name) -> Audio` reads tests/fixtures/<name>.wav (16 kHz mono) with hound
  #[test] #[ignore = "gpu"] fn translates_short_phrase() {
      let d = DataDir::resolve(); prepare_runtime(&d.runtime_dir()).unwrap();
      let mut asr = Asr::load(&d.whisper_model(), &d.vad_model()).unwrap();
      asr.warm_up().unwrap();
      let r = asr.translate(&fixture("pt_curta"), Some("Gaming callouts: push")).unwrap();
      assert!(r.text.to_lowercase().contains("enemy"), "{}", r.text);
  }
  #[test] #[ignore = "gpu"] fn silence_gives_empty_text() {
      // fixture("silencio") → r.text.trim().is_empty() || discard_reason(&r.text, r.no_speech_prob, 0.6).is_some()
  }
  #[test] #[ignore = "gpu"] fn missing_runtime_dir_names_the_file() {
      let e = prepare_runtime(Path::new("Z:/nope")).unwrap_err();
      assert!(e.to_string().contains("onnxruntime.dll"));
  }
  ```

- [ ] **Step 2: Run to verify they fail**

  Run: `cargo test -p rrt-engine --test gpu_asr -- --ignored`
  Expected: compile error (types not defined).

- [ ] **Step 3: Implement `audio_types.rs`, `runtime.rs`, `asr.rs` and `build.rs`**

  Base `asr.rs` on the spike's `Asr`, adding VAD:
  1. `set_vad_model_path(Some(..))`
  2. `enable_vad(true)`

  The first whisper build compiles CUDA kernels and takes several minutes; run it in the background.

- [ ] **Step 4: Run the GPU tests from a shell whose PATH has no CUDA dirs**

  Run: `. .\scripts\rust-env.ps1; $env:PATH = ($env:PATH -split ';' | ? { $_ -notmatch 'CUDA|nvidia' }) -join ';'; cargo test -p rrt-engine --test gpu_asr -- --ignored`
  Expected: 3 passed. This proves delay-load + `prepare_runtime` work without the toolkit on PATH.

- [ ] **Step 5: Commit**

  `git commit -m "feat(engine): whisper ASR with VAD and runtime DLL loading"`

---

### Task 5: Kokoro TTS (espeak + ort)

**Files:**
- Create: `crates/engine/src/espeak.rs`, `crates/engine/src/voices.rs`, `crates/engine/src/tts.rs`
- Modify: `crates/engine/Cargo.toml` (`ort = { version = "2.0.0-rc.15", default-features = false, features = ["load-dynamic","cuda","std"] }`, `libloading`, `zip`, `serde_json`)
- Test: unit test in `voices.rs`; `crates/engine/tests/gpu_tts.rs` (`#[ignore = "gpu"]`)

**Interfaces:**
- Consumes: `Audio`, `prepare_runtime`, `DataDir`, `EngineError` (Tasks 1, 4).
- Produces:
  - `pub struct Tts`
    - `Tts::load(dir: &DataDir, voice: &str, speed: f32) -> Result<Tts, EngineError>`
      - ort env from `dir.runtime_dir()/onnxruntime.dll`;
      - CUDA EP with `.error_on_failure()`;
      - an unknown voice is `EngineError::Model("voz … não existe")`.
    - `fn synthesize(&mut self, text: &str) -> Result<Audio, EngineError>`: 24 kHz.
    - `fn warm_up(&mut self) -> Result<(), EngineError>`: synthesizes "Ready.".
  - `espeak::Espeak` and `voices::VoiceStyles`: as in the spike.

Port `espeak.rs` and `voices.rs` from the spike unchanged except for error types. Kokoro input:
- `tokens = [0, ids..., 0]` (i64, shape `[1, n]`);
- `style = voice.for_tokens(len(ids))` (shape `[1, 256]`);
- `speed` (shape `[1]`).

Output `"audio"`.

**Silence trim (new vs the spike):** trim leading and trailing silence where `|x| < 0.01` for longer than 20 ms, keeping 30 ms of margin. Python's kokoro-onnx trims too, and untrimmed silence adds latency.

- [ ] **Step 1: Write the failing tests**

  ```rust
  // voices.rs — build an in-memory .npz with one 3x1x256 f32 array named "x.npy"
  #[test] fn style_row_follows_token_count_and_clamps() {
      assert_eq!(v.for_tokens(1)[0], row0_first); assert_eq!(v.for_tokens(999)[0], row2_first);
  }
  // tests/gpu_tts.rs
  #[test] #[ignore = "gpu"] fn phonemes_match_python_reference() {
      // reference from %USERPROFILE%\.tts-robrun\spike-rust\referencia_fonemas.txt
      assert_eq!(espeak.phonemize("Hello, world.").unwrap(), "həlˈoʊ, wˈɜːld.");
      assert_eq!(espeak.phonemize("I need ammo; who has some?").unwrap(), "aɪ nˈiːd ˈæmoʊ; hˈuː hɐz sˌʌm?");
  }
  #[test] #[ignore = "gpu"] fn synthesizes_audible_speech_without_long_silence() {
      let a = tts.synthesize("Watch out, two enemies behind the wall.").unwrap();
      assert_eq!(a.rate, 24_000); assert!(a.duration_s() > 1.0 && a.duration_s() < 5.0);
      assert!(a.samples[..(0.05 * 24_000.0) as usize].iter().any(|s| s.abs() > 0.01)); // trimmed head
  }
  #[test] #[ignore = "gpu"] fn unknown_voice_is_a_clear_error() { /* Tts::load(.., "xx_nobody", 1.0) → Err containing "xx_nobody" */ }
  ```

- [ ] **Step 2: Run to verify they fail**

  Run: `cargo test -p rrt-engine voices:: ; cargo test -p rrt-engine --test gpu_tts -- --ignored`
  Expected: FAIL.

- [ ] **Step 3: Implement `espeak.rs`, `voices.rs`, `tts.rs`**

- [ ] **Step 4: Run to verify they pass**

  Same commands.
  Expected: all pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(engine): Kokoro TTS with espeak phonemes on CUDA"`

---

### Task 6: Audio devices, recorder and dual output

**Files:**
- Create: `crates/engine/src/devices.rs`, `crates/engine/src/recorder.rs`, `crates/engine/src/output.rs`, `crates/engine/src/resample.rs`
- Modify: `crates/engine/Cargo.toml` (`cpal`, `rubato`, `ringbuf`)
- Test: unit tests in each file; `#[ignore = "audio"]` smoke test in `output.rs`

**Interfaces:**
- Consumes: `Audio`, `EngineError`, `Settings`.
- Produces:
  - **Device resolution**
    - `pub struct DeviceInfo { pub name: String, pub input: bool, pub output: bool }`
    - `pub fn list_devices() -> Vec<DeviceInfo>`: cpal default host (WASAPI).
    - `pub fn resolve_device(query: &str, want_output: bool, all: &[DeviceInfo], default: Option<&str>) -> Result<String, EngineError>`:
      - case-insensitive substring match on the name;
      - an empty query falls back to `default`;
      - no match is `EngineError::Device` listing the available names.
    - `pub fn resolve_all(s: &Settings, all: &[DeviceInfo], default_in: Option<&str>, default_out: Option<&str>) -> Result<(String, String, String), EngineError>` → (mic, cable, headset).
      - The headset is never the cable. If the resolved headset equals the cable, it is `EngineError::Device("O fone está apontando para o CABLE…")` (Review Focus 1).
  - **Recording**
    - `pub fn resample(audio: &Audio, rate: u32) -> Audio`: rubato; identity when the rates match.
    - `pub struct RecordBuffer`: pure and testable.
      - `RecordBuffer::new(rate: u32, max_s: f32)`
      - `fn start(&mut self)`
      - `fn push(&mut self, interleaved: &[f32], channels: usize)`: downmixes to mono, ignored unless started, capped at `max_s`.
      - `fn take(&mut self) -> Audio`: stops recording.
    - `pub struct Recorder`
      - `Recorder::open(device: &str, max_s: f32) -> Result<Recorder, EngineError>`: the input stream stays open.
      - `fn start(&self)`
      - `fn stop_after(&self, tail: Duration, deliver: impl FnOnce(Audio) + Send + 'static)`: a timer thread; delivers 16 kHz audio.
  - **Output**
    - `pub trait Sink: Send { fn play(&mut self, audio: &Audio) -> Result<(), EngineError>; }`
      - Blocks until the audio has been handed to the device ring buffer and drained.
    - `pub struct DeviceSink`
      - `DeviceSink::open(device: &str, volume: f32) -> Result<DeviceSink, EngineError>`
      - A persistent cpal output stream fed from a `ringbuf`. Resamples to the device rate. Silence when empty.
    - `pub type OnceFn = Box<dyn FnOnce() + Send>`
    - `pub trait Player: Send + Sync { fn enqueue(&self, audio: Audio, on_start: Option<OnceFn>, on_done: Option<OnceFn>); }`
    - `pub struct DualPlayer`, which implements `Player`.
      - `DualPlayer::new(cable: Box<dyn Sink>, headset: Option<Box<dyn Sink>>, warn: impl Fn(String) + Send + Sync + 'static) -> DualPlayer`
      - A FIFO worker thread. For each item it:
        1. calls `on_start`;
        2. plays on the cable and the headset at the same time (headset on its own thread);
        3. calls `on_done`.
      - **Headset failure:** `warn("Fone falhou: …")` once, and the headset is dropped. The cable keeps playing (Review Focus 4).
      - **Cable error:** `warn` it; `on_done` is still called.

- [ ] **Step 1: Write the failing tests**

  ```rust
  // devices.rs
  fn devs() -> Vec<DeviceInfo> { vec![out("CABLE Input (VB-Audio Virtual Cable)"), out("Fones (HyperX Cloud II)"), inp("Microfone (fifine)")] }
  #[test] fn substring_match_is_case_insensitive() { assert_eq!(resolve_device("hyperx", true, &devs(), None).unwrap(), "Fones (HyperX Cloud II)"); }
  #[test] fn headset_defaulting_to_cable_is_an_error() {       // Review Focus 1
      let s = Settings { headset: "".into(), ..Default::default() };
      let e = resolve_all(&s, &devs(), Some("Microfone (fifine)"), Some("CABLE Input (VB-Audio Virtual Cable)")).unwrap_err();
      assert!(e.to_string().contains("CABLE"));
  }
  #[test] fn unknown_device_lists_names() { /* query "xyz" → error text contains "HyperX" */ }
  // recorder.rs
  #[test] fn buffer_ignores_audio_before_start_and_caps_length() {
      let mut b = RecordBuffer::new(48_000, 1.0);
      b.push(&[0.5; 960], 2); b.start(); b.push(&vec![0.2; 2 * 60_000], 2);
      let a = b.take(); assert_eq!(a.samples.len(), 48_000); assert!((a.samples[0] - 0.2).abs() < 1e-6);
  }
  #[test] fn resample_48k_to_16k_keeps_duration() { /* 1 s at 48k → 16_000 ± 32 samples */ }
  // output.rs — FakeSink records calls into Arc<Mutex<Vec<String>>>; FailingSink returns Err
  #[test] fn plays_in_order_and_calls_callbacks() { /* enqueue a,b → log == ["start a","cable a","done a","start b",...] */ }
  #[test] fn headset_failure_keeps_cable_and_warns_once() {     // Review Focus 4
      // DualPlayer::new(FakeSink, Some(FailingSink), warn) ; enqueue 2 items → cable played 2x, warn called 1x, both on_done called
  }
  ```

- [ ] **Step 2: Run to verify they fail**

  Run: `cargo test -p rrt-engine devices:: recorder:: output::`
  Expected: FAIL.

- [ ] **Step 3: Implement `devices.rs`, `resample.rs`, `recorder.rs`, `output.rs`**

- [ ] **Step 4: Run to verify they pass**

  Run: `cargo test -p rrt-engine`
  Expected: all pass.

- [ ] **Step 5: Headset-only smoke test**

  Add `#[test] #[ignore = "audio"] fn beep_on_headset()`: it opens a `DeviceSink` on the `settings.toml` headset and plays 0.3 s of 440 Hz at volume 0.3. **Never open the CABLE in tests.**

  Run: `cargo test -p rrt-engine beep_on_headset -- --ignored`
  Expected: passes. The user hears a beep in the headset.

- [ ] **Step 6: Commit**

  `git commit -m "feat(engine): device resolution, recorder and dual output"`

---

### Task 7: Pipeline

**Files:**
- Create: `crates/engine/src/pipeline.rs`
- Test: unit tests in `pipeline.rs` with fakes

**Interfaces:**
- Consumes:
  - `split_chunks`, `discard_reason`, `DiscardReason` (Task 2);
  - `Audio`, `AsrResult` (Task 4);
  - `Player`, `OnceFn` (Task 6).
- Produces:
  - `pub trait Translator: Send { fn translate(&mut self, audio: &Audio) -> Result<AsrResult, EngineError>; }`, with `impl Translator for (Asr, Option<String>)`. The `String` is the glossary hint.
  - `pub trait Synthesizer: Send { fn synthesize(&mut self, text: &str) -> Result<Audio, EngineError>; }`, with `impl Synthesizer for Tts`.
  - `pub enum Notification`, with `serde::Serialize` tagged as `#[serde(tag = "state")]`:
    - `Ready`
    - `Recording`
    - `Translating`
    - `Speaking { en: String, latency_ms: u64 }`
    - `Ignored { reason: DiscardReason, en: Option<String> }`
    - `Error { message: String }`
  - `pub struct PipelineConfig { pub min_speech_s: f32, pub no_speech_threshold: f32 }`
  - `pub struct Pipeline`
    - `Pipeline::new(translator: Box<dyn Translator>, synth: Box<dyn Synthesizer>, player: Arc<dyn Player>, cfg: PipelineConfig, notify: Arc<dyn Fn(Notification) + Send + Sync>) -> Pipeline`
    - `fn submit(&self, audio: Audio, released_at: Instant)`
    - `fn wait_idle(&self)`
    - `fn shutdown(self)`

**Behavior** (= Python `pipeline.py`):
- **Queue:** one worker thread processes submitted phrases in FIFO order.
- **Each phrase:**
  1. `TooShort` when shorter than `min_speech_s`;
  2. `Translating`;
  3. translate;
  4. `discard_reason`, or `Empty` when the text is blank;
  5. `split_chunks`;
  6. each chunk is synthesized and enqueued in order.
- **Notifications:**
  - the first chunk's `on_start` notifies `Speaking` with `latency_ms` measured from `released_at`;
  - the last chunk's `on_done` completes the phrase;
  - when the pending count drops to 0, notify `Ready`.
- **Errors:** any error notifies `Error` and completes the phrase. The worker never dies.

- [ ] **Step 1: Write the failing tests**

  ```rust
  // FakeTranslator returns a scripted AsrResult; FakeSynth returns 0.1 s of zeros per chunk and logs text;
  // FakePlayer calls on_start/on_done immediately and logs chunks; notifications collected in Arc<Mutex<Vec<Notification>>>
  #[test] fn speaks_chunks_in_order_then_ready() {
      // translator → "He's low on health, let's push now on the right"
      // player log == ["He's low on health,", "let's push now on the right"]; notes end with [Speaking{..}, Ready]
  }
  #[test] fn short_audio_is_ignored_without_translating() { /* 0.2 s → Ignored{TooShort}, translator never called, then Ready */ }
  #[test] fn hallucination_and_silence_never_reach_the_player() {   // Review Focus 5
      // "Thanks for watching!" → Ignored{Hallucination}; "" → Ignored{Empty}; player log empty
  }
  #[test] fn synth_error_reports_and_keeps_working() { /* first phrase synth Err → Error{..}; second phrase still spoken; Ready at end */ }
  #[test] fn latency_is_measured_from_release() { /* released_at = now - 300ms → latency_ms >= 300 */ }
  ```

- [ ] **Step 2: Run to verify they fail**

  Run: `cargo test -p rrt-engine pipeline::`
  Expected: FAIL.

- [ ] **Step 3: Implement `pipeline.rs`**

- [ ] **Step 4: Run to verify they pass**

  Run: `cargo test -p rrt-engine`
  Expected: all pass.

- [ ] **Step 5: Commit**

  `git commit -m "feat(engine): translation pipeline with notifications"`

---

### Task 8: Benchmark binary (stage 1 acceptance)

**Files:**
- Create: `crates/engine/src/bin/benchmark.rs`
- Create: `docs/superpowers/benchmarks/2026-12-03-rust-etapa1.md` (results)

**Interfaces:**
- Consumes: `DataDir`, `prepare_runtime`, `Asr`, `Tts`, `Glossary`, `split_chunks` (Tasks 1–5).

**Behavior:**
- **Load:** load and warm up everything. Read the VRAM used before and after via `nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits`.
- **Repeat:** for each of `pt_curta`, `pt_media`, `pt_longa`, run 5 times:
  1. `translate` with the glossary hint;
  2. `split_chunks`;
  3. synthesize the first chunk.
- **Print** median/max for asr, tts and total, plus the English text.
- **Verdict:** check the §9 targets (500/550/900 ms, VRAM delta ≤ 2000 MB). Print `RESULTADO: PASSOU` or `RESULTADO: FALHOU` and exit 1 on failure.

- [ ] **Step 1: Write `benchmark.rs`**

  Same measurement as the spike `main.rs` and `scripts/benchmark.py`.

- [ ] **Step 2: Run it**

  Run: `cargo run -p rrt-engine --release --bin benchmark`
  Expected: `RESULTADO: PASSOU`.

  If `longa` fails only because of TTS time, check that Task 2's long-chunk cut is in effect. If VAD pushes asr over the target, record the numbers with and without VAD in the results doc and stop to ask; do not silently drop VAD.

- [ ] **Step 3: Record the results and commit**

  Write the table (with the Python and spike numbers from `2026-12-03-spike-rust.md` for comparison) to `docs/superpowers/benchmarks/2026-12-03-rust-etapa1.md`.
  `git commit -m "feat(engine): benchmark binary; stage 1 results"`

---

### Task 9: Minimal Tauri app

**Files:**
- Create: `app/src-tauri/Cargo.toml` (package `rrt-app`; `tauri = { version = "2", features = ["custom-protocol"] }`, `tauri-build = "2"`, `rrt-engine = { path = "../../crates/engine" }`)
- Create: `app/src-tauri/build.rs` (`tauri_build::build()` + the same `/DELAYLOAD` lines as Task 4)
- Create: `app/src-tauri/tauri.conf.json`, `app/src-tauri/icons/icon.ico`, `app/src-tauri/capabilities/default.json`, `app/src-tauri/src/main.rs`, `app/src-tauri/src/engine_host.rs`
- Create: `app/ui/index.html`, `app/ui/main.js`, `app/ui/style.css`

**Interfaces:**
- Consumes: everything from Tasks 1–7.
- Produces:
  - Tauri event `"engine://notification"` with payload `Notification` (serialized).
  - Tauri event `"engine://fatal"` with payload `{ message: String }` for startup errors.

**Behavior:**
- **Window** (`tauri.conf.json`):
  - title "Tradutor Rob Run", 380×170, always on top, resizable false;
  - `frontendDist: "../ui"`, no `devUrl`.
  - `custom-protocol` is enabled in Cargo.toml so a plain `cargo build` embeds the UI without the Tauri CLI.
- **Startup** (`engine_host.rs`), on a background thread so the window shows at once with "carregando modelos…":
  1. `DataDir::resolve`;
  2. `Settings::load`;
  3. `Glossary::load`;
  4. `prepare_runtime`;
  5. resolve devices (`resolve_all`, using cpal's default input and output names);
  6. `Asr::load` + `warm_up`;
  7. `Tts::load` + `warm_up`;
  8. `DeviceSink`s (headset optional: on failure, warn and continue);
  9. `DualPlayer`, `Pipeline`, `Recorder::open`;
  10. `KeyPoller::spawn`.

  Any error emits `engine://fatal` with the `EngineError` text. The UI shows it in red with: "Confira o settings.toml em <data dir> e reinicie."
- **Key wiring:**
  - `allowed` is `FocusWatcher::game_focused`, or `|| true` when `only_when_game_focused` is false.
  - `Pressed` → `recorder.start()` + emit `Recording`.
  - `Released(t)` → `recorder.stop_after(200 ms, |a| pipeline.submit(a, t))`.
- **UI** (Portuguese, dark, follows the layout C colors in `.superpowers/brainstorm/layout-c-v2.html`):
  - **Top line:** status dot + state text:
    - `Ready` → "pronto"
    - `Recording` → "gravando…"
    - `Translating` → "traduzindo…"
    - `Speaking` → "enviando"
    - `Ignored` → "ignorado (" + reason label + ")"
    - `Error` → "erro: " + message
  - **Below:** "enviei: <en>" and "latência: <ms> ms" from the last `Speaking`.
  - **Footer:** "segure T no Rob Run".
  - `main.js` uses `window.__TAURI__.event.listen` (enable `app.withGlobalTauri: true`).
- **Icon:** generate a placeholder `icons/icon.ico` once with PowerShell `System.Drawing`: a 256×256 dark square with an orange "T", saved via `Icon.FromHandle(bitmap.GetHicon()).Save(...)`. Commit the file.

- [ ] **Step 1: Build**

  Run: `cargo build -p rrt-app --release`
  Expected: `Finished`.

- [ ] **Step 2: Startup check without the CUDA toolkit on PATH and without the game**

  Run (PATH stripped as in Task 4 Step 4): `& "$env:CARGO_TARGET_DIR\release\rrt-app.exe"`
  Expected:
  - the window opens on top with "carregando modelos…", then "pronto" within ~15 s;
  - holding T in another window does nothing (the game is not focused);
  - closing the window ends the process.

- [ ] **Step 3: Startup error check**

  Temporarily set `cable = "nao-existe"` in `rust-data\settings.toml`, run again, then restore.
  Expected: a red message listing the available device names. No crash.

- [ ] **Step 4: User check in the game**

  **Stop and ask the user.** Never play audio into the CABLE with the game open without them. They run `iniciar-rust.bat` with Rob Run open, hold T, speak, and confirm both:
  - the teammates (or the in-game mic test) hear English and the headset plays it quietly;
  - FPS is not noticeably affected.

- [ ] **Step 5: Update the README and commit**

  Add a short "Versão Rust (em desenvolvimento)" section:
  - `scripts\rust-dev-setup.ps1` once;
  - `cargo build -p rrt-app --release`;
  - `iniciar-rust.bat`;
  - `rust-data\settings.toml` for devices.

  `git commit -m "feat(app): minimal Tauri window wired to the engine"`
