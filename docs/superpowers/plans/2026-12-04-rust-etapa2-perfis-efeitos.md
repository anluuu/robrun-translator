# Rust Stage 2 (Profiles and Effects) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Voice profiles with effects for the translated voice:
- the 4 default profiles (Michael, Robô, Rádio, Esquilo);
- F6 cycles through them in game;
- the "ajustar efeitos" drawer edits them;
- "▶ Ouvir" and "🎤 Testar com minha voz" play only on the headset.

**Architecture:**
- **Profiles:** a `ProfileBook` (`profiles.toml`) owns the profiles and which one is active. Each phrase takes a snapshot of the active profile when it is submitted, so pressing F6 mid-phrase never mixes two voices.
- **Pitch:** done inside Kokoro, with no DSP:
  - Kokoro synthesizes at `speed / r`, where `r = 2^(semitones/12)`.
  - The clip is then labelled with sample rate `24000·r`. The output resampler plays it back at normal speed with the pitch raised or lowered by `r`.
  - Result: zero added latency, no artifacts, and formants shift with the pitch (the "esquilo" sound).
- **Other effects:** a stateful `EffectChain` (robot, radio, echo, megaphone):
  - one chain per phrase, carried across its chunks;
  - the echo tail is appended only after the last chunk;
  - the same streaming chain is reused for the live voice in stage 3.
- **Routes:** playback gets a `Route`. `Game` goes to the CABLE and the headset; `HeadsetOnly` goes to the headset and never to the CABLE.
- **Keys:** the key poller also reports single-press "taps" (F6 now, the soundboard keys in stage 3).

**Tech Stack:** unchanged from stage 1: Rust 1.100 (edition 2024), `cpal`/`rubato`/`ringbuf`, `ort`, `whisper-rs`, Tauri 2 with plain HTML/JS. No new crates: the effects are hand-written biquads, tanh and a delay line.

**Spec:** `docs/superpowers/specs/2026-12-03-tradutor-rust-design.md`
- Stage 2 = §11.2 "Perfis e efeitos".
- See also §6 Efeitos/Perfis, §7 Gaveta "ajustar efeitos" and §8 "Nada vai para o jogo sem querer".
- The approved look is `.superpowers/brainstorm/layout-c-v2.html` (right-hand window: the drawer).

## Global Constraints

**Code and anti-cheat**
- Code, identifiers, comments and commits are in English. UI text is in Brazilian Portuguese.
- Edit source with Edit/Write or `[IO.File]` (UTF-8, no BOM), never with `Get-Content`/`Set-Content`.
- Anti-cheat rules from stage 1 still hold:
  - keys are read only, with `GetAsyncKeyState`;
  - no `SendInput`;
  - no handle to the game process;
  - focus is read with `GetForegroundWindow` + Toolhelp.

**Never into the game by accident**
- "▶ Ouvir", "🎤 Testar com minha voz" and anything else started from the window play with `Route::HeadsetOnly`.
- `HeadsetOnly` never touches the CABLE sink, not even when the headset is missing. In that case it warns instead.
- Tests never open the CABLE device.

**Profiles** (spec §6)
- Each profile has: name, emoji, Kokoro English voice, speed, pitch in semitones, and a list of effects with intensity.
- F6 moves to the next profile, wrapping around, only while the game is focused. The default key is `profile_key = "F6"` in settings.toml.

**Default profiles** (exact values):

| name | emoji | voice | speed | pitch | effects |
|---|---|---|---|---|---|
| Michael | 🎙 | am_michael | 1.0 | 0 | — |
| Robô | 🤖 | am_adam | 1.0 | −4 | robot 0.7 |
| Rádio | 📻 | am_michael | 1.0 | 0 | radio 0.8 |
| Esquilo | 🐿 | am_michael | 1.0 | +7 | — |

**Value limits**
- speed 0.5–2.0
- pitch −12..=+12 semitones (integer)
- effect intensity 0.0–1.0
- 1 to 8 profiles
- name 1–20 characters
- each effect kind at most once per profile

**Effect parameters** (fixed; intensity `i` scales them)
- **robot:**
  - ring modulation by a 70 Hz sine;
  - wet/dry mix = i.
- **radio:**
  - high-pass 300 Hz → low-pass 3400 Hz, each 2 cascaded RBJ biquads with Q 0.707;
  - tanh drive `1 + 4i`, normalized by `tanh(drive)`;
  - hiss = deterministic white noise at amplitude `0.004·i`;
  - mix = i.
- **megaphone:**
  - high-pass 500 Hz → low-pass 2500 Hz, each 2 cascaded biquads;
  - tanh drive `1 + 8i`, normalized;
  - mix = i.
- **echo:**
  - delay 180 ms;
  - feedback `0.45·i`;
  - echo level `0.6·i`;
  - the tail runs until the delay line falls below 1e-4 peak, capped at 2.0 s.
- **Fixed order:** robot → megaphone → radio → echo, whatever the list order. The output is hard-limited to [−1, 1].

**Pitch through Kokoro**
- `r = 2^(pitch/12)`.
- Kokoro speed = `speed / r`, clamped to [0.4, 2.5]. Outside that range the speech speed drifts a little and pitch wins.
- Output rate = `24000·r` rounded to a multiple of 100 Hz. The rounding error is under 0.01 semitone, and multiples of 100 keep rubato's FFT ratios small.

**Latency**
- §9 targets still hold for the Michael profile (median of 5): curta ≤ 500, media ≤ 550, longa ≤ 900 ms, VRAM ≤ 2000 MB.
- Effects must not measurably move them. Other profiles are measured for information only.

**Build and branch**
- Branch `profiles-effects` from `main`.
- `CARGO_TARGET_DIR=%USERPROFILE%\.tts-robrun\target`.
- Dev data dir `RRT_DATA_DIR=%USERPROFILE%\.tts-robrun\rust-data`.
- Tests run with `powershell.exe -NoProfile -File scripts/test-engine.ps1 [-Gpu]`, which ends with a `TOTAL:` line.

## Review Focus

1. **A preview or test with no headset configured, or with the headset gone.** It must not fall back to the CABLE. It shows "Sem fone: …" and the phrase still finishes (UI back to "pronto"). (Test in Task 4.)
2. **F6 pressed outside the game, or held down.** Outside the game there is no switch. Held, it switches exactly once. If it was pressed outside the game, focusing the game mid-hold does not fire. (Test in Task 5.)
3. **`profiles.toml` missing, hand-edited wrong, or saved by Notepad with a BOM.**
   - Missing → defaults, written on the first save.
   - BOM → loads.
   - Invalid → `EngineError::Settings` naming the file and the field.
   - An active index out of range → clamped to 0, not an error.

   (Test in Task 1.)
4. **Echo across chunks.** The tail must not be inserted between chunks (it would delay the second chunk by up to 2 s). Chunked processing must equal one-shot processing. (Tests in Tasks 2 and 4.)
5. **A full-scale input through megaphone at intensity 1.** The output must stay within [−1, 1], so teammates' ears and the CABLE are never hit by clipping beyond full scale. (Test in Task 2.)

---

### Task 1: Profiles file and settings

**Files:**
- Create: `crates/engine/src/profiles.rs`
- Modify: `crates/engine/src/lib.rs` (add `pub mod profiles;`, re-export `ProfileBook`)
- Modify: `crates/engine/src/paths.rs` (`profiles_file()` = `root/profiles.toml`)
- Modify: `crates/engine/src/settings.rs`: remove `voice` and `speed`, which now live in profiles; add `profile_key: String` (default `"F6"`, validated with `Key::parse`, must differ from `talk_key`)

**Interfaces:**
- Produces (serde: TOML in the file, JSON to the UI; enum values lowercase):
  - `pub enum EffectKind { Robot, Radio, Echo, Megaphone }`
  - `pub struct EffectSetting { pub kind: EffectKind, pub intensity: f32 }`
  - `pub struct Profile { pub name: String, pub emoji: String, pub voice: String, pub speed: f32, pub pitch: i32, pub effects: Vec<EffectSetting> }`
  - `pub struct ProfileBook { pub active: usize, pub profiles: Vec<Profile> }` (`Clone`, `Serialize`, `Deserialize`, `PartialEq`, `Debug`)
- `ProfileBook` methods:
  - `ProfileBook::defaults() -> ProfileBook`
  - `ProfileBook::load(path: &Path) -> Result<ProfileBook, EngineError>`
  - `ProfileBook::save(&self, path: &Path) -> Result<(), EngineError>`: writes `profiles.toml.tmp`, then renames it over the file.
  - `active_profile(&self) -> &Profile`
  - `next(&mut self) -> &Profile`
  - `select(&mut self, index: usize) -> Result<(), EngineError>`
  - `upsert(&mut self, index: Option<usize>, profile: Profile) -> Result<usize, EngineError>`: `None` appends; returns the index.
  - `remove(&mut self, index: usize) -> Result<(), EngineError>`
- `Profile::validate(&self) -> Result<(), EngineError>`: limits from Global Constraints; messages are in Portuguese and name the field.
- `DataDir::profiles_file(&self) -> PathBuf`

- [ ] **Step 1: Write the failing tests** in `profiles.rs`:
  - `defaults_are_the_four_spec_profiles`: names `["Michael","Robô","Rádio","Esquilo"]`; Robô is `am_adam`, pitch −4, `[robot 0.7]`; Esquilo pitch 7; `active == 0`.
  - `missing_file_gives_defaults`
  - `save_then_load_round_trips`: change one profile, select 2, save into a tempdir, load, and compare equal.
  - `file_with_bom_loads`
  - `out_of_range_values_are_errors_naming_the_field`: speed 3.0 → the message contains "speed"; pitch 13 → "pitch"; intensity 1.5 → "intensity"; duplicate robot → "robot".
  - `active_out_of_range_is_clamped_to_zero`
  - `next_wraps_around`: 4 calls from 0 → 1, 2, 3, 0.
  - `remove_keeps_at_least_one_and_fixes_active`: removing the active last profile moves active to the new last; removing the only profile → Err.
  - `upsert_appends_and_limits_to_eight`
  - In `settings.rs`: `profile_key_defaults_to_f6` and `profile_key_equal_to_talk_key_is_error`.
- [ ] **Step 2:** Run `cargo test -p rrt-engine profiles settings`. Expected: compile errors or FAIL (the module does not exist).
- [ ] **Step 3:** Implement. Use the same TOML + BOM-strip + `deny_unknown_fields` pattern as `settings.rs`. Check that `rust-data/settings.toml` holds no `voice`/`speed` (it holds only mic/cable/headset today).
- [ ] **Step 4:** Run `cargo test -p rrt-engine`. Expected: everything passes. Fix every compile break the removed `Settings::voice/speed` causes in `benchmark.rs` and `engine_host.rs` by using `ProfileBook::defaults().active_profile()` for now (Task 3 changes the TTS signature properly).
- [ ] **Step 5:** Commit `feat(engine): voice profiles file with the four default profiles`.

### Task 2: Effect chain

**Files:**
- Create: `crates/engine/src/effects.rs`
- Modify: `crates/engine/src/lib.rs`

**Interfaces:**
- Consumes: `EffectSetting` and `EffectKind` (Task 1).
- Produces:
  - `pub struct EffectChain`
  - `EffectChain::new(effects: &[EffectSetting], rate: u32) -> EffectChain`
  - `process(&mut self, samples: &mut [f32])`: in place, stateful across calls.
  - `tail(&mut self) -> Vec<f32>`: the echo remainder after the input ends; empty when there is no echo.
  - `is_identity(&self) -> bool`: true when there are no effects or all intensities are 0.

- [ ] **Step 1: Write the failing tests** (sine generator and a Goertzel magnitude helper in the test module):
  - `empty_chain_leaves_audio_untouched`: exact equality.
  - `zero_intensity_is_identity_for_every_kind`: max abs difference < 1e-6.
  - `radio_cuts_lows_and_highs`: at 24 kHz, 0.5-amplitude sines; the output RMS at 100 Hz and at 8 kHz is ≥ 12 dB below the RMS at 1 kHz (intensity 1).
  - `megaphone_is_narrower_than_radio`: at 400 Hz, megaphone attenuates more than radio does.
  - `robot_moves_energy_to_sidebands`: 1 kHz sine, robot 1.0; Goertzel at 930 Hz and 1070 Hz is each ≥ 6× the magnitude at 1000 Hz.
  - `echo_repeats_an_impulse_after_180ms`: impulse at 0; the output at sample `0.18·rate` ≈ `0.6` (±0.01) at intensity 1.
  - `echo_tail_decays_and_is_bounded`: `tail()` length ≤ `2.0·rate`, its last 10 ms peak < 1e-3, and a second `tail()` is empty.
  - `chunked_processing_equals_one_shot`: radio + robot + echo over 1 s of noise; process in one call vs in chunks of 137 samples; the outputs and tails are equal within 1e-5 (the hiss generator must be part of the state, not reseeded per call).
  - `full_scale_megaphone_never_exceeds_one`: square wave at ±1.0, megaphone 1.0 + echo 1.0; every sample in output and tail is within [−1, 1].
- [ ] **Step 2:** Run `cargo test -p rrt-engine effects`. Expected: FAIL (compile).
- [ ] **Step 3:** Implement with the Global Constraints parameters:
  - RBJ biquads (direct form I);
  - one 70 Hz oscillator phase kept in state;
  - xorshift32 for the hiss, seeded with a constant;
  - an echo ring buffer sized `0.18·rate`;
  - apply the effects in the fixed order.
- [ ] **Step 4:** Run `cargo test -p rrt-engine`. Expected: all pass.
- [ ] **Step 5:** Commit `feat(engine): effect chain (robot, radio, echo, megaphone)`.

### Task 3: Voices list, voice cache and pitch in TTS

**Files:**
- Modify: `crates/engine/src/voices.rs`: `pub fn list_english_voices(npz: &Path) -> Result<Vec<String>, EngineError>` returns entry names matching `^[ab][fm]_`, without `.npy`, sorted.
- Modify: `crates/engine/src/tts.rs`
- Modify: `crates/engine/tests/gpu_tts.rs`
- Modify: `crates/engine/src/pipeline.rs`: `Synthesizer::synthesize(&mut self, text: &str, spec: &VoiceSpec)`. Until Task 4, the worker passes the Michael default's `VoiceSpec`, and the FakeSynth takes the new argument.
- Modify: `crates/engine/src/bin/benchmark.rs`: synthesize with the Michael profile; add flag `--profile <name>` (read from `profiles.toml`, else from the defaults; informational, prints the profile name next to RESULTADO).

**Interfaces:**
- Produces:
  - `pub struct VoiceSpec { pub voice: String, pub speed: f32, pub pitch: i32 }`
  - `impl From<&Profile> for VoiceSpec`
  - `pub fn pitch_plan(speed: f32, pitch: i32) -> (f32 /*kokoro speed*/, u32 /*output rate*/)`
  - `Tts::load(dir: &DataDir) -> Result<Tts, EngineError>`: no voice argument any more. It caches `VoiceStyles` per name, loaded lazily.
  - `Tts::synthesize(&mut self, text: &str, spec: &VoiceSpec) -> Result<Audio, EngineError>`: `Audio.rate` = the planned rate.
  - `Tts::warm_up(&mut self, spec: &VoiceSpec)`

- [ ] **Step 1: Write the failing tests**:
  - `pitch_plan_is_identity_at_zero`: `(1.0, 0)` → `(1.0, 24000)`.
  - `pitch_plan_octaves`: `(1.0, 12)` → `(0.5, 48000)`; `(1.0, −12)` → `(2.0, 12000)`.
  - `pitch_plan_clamps_kokoro_speed`: `(2.0, −12)` → speed `2.5`; `(0.5, 12)` → speed `0.4`.
  - `pitch_plan_rate_is_a_multiple_of_100`: for every pitch in −12..=12 the rate % 100 == 0 and is within 0.01 semitone of `24000·2^(p/12)`.
  - `lists_only_english_voices_sorted`: an npz holding `pf_dora, am_adam, af_bella, zm_yunxi` → `["af_bella","am_adam"]`. Extend the `npz_with` helper to take several names.
  - GPU, ignored, in `gpu_tts.rs`: `pitch_keeps_duration`: "Enemy on the left." at pitch 0 and pitch +7; the durations (`samples / rate`) are within 15 % of each other, and the +7 clip's rate is 36000 (24000·2^(7/12) = 35959 → 36000).
  - GPU, ignored, in `gpu_tts.rs`: `switching_voice_works`: am_michael then am_adam; both are non-empty and different.
- [ ] **Step 2:** Run `cargo test -p rrt-engine tts voices`. Expected: FAIL (compile).
- [ ] **Step 3:** Implement. Unknown voice → `EngineError::Model("voz X não existe")` from the cache, at synthesis time.
- [ ] **Step 4:** Run `powershell.exe -NoProfile -File scripts/test-engine.ps1 -Gpu`. Expected: `TOTAL: … 0 failed`.
- [ ] **Step 5:** Commit `feat(engine): per-phrase voice and pitch through Kokoro speed and output rate`.

### Task 4: Routes, per-phrase profile and effects in the pipeline

**Files:**
- Modify: `crates/engine/src/output.rs`
- Modify: `crates/engine/src/pipeline.rs`

**Interfaces:**
- Consumes: `Profile` (Task 1), `EffectChain` (Task 2), `VoiceSpec` (Task 3).
- Produces in `output.rs`:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Route { Game, HeadsetOnly }`
  - `Player::enqueue(&self, audio: Audio, route: Route, on_start: Option<OnceFn>, on_done: Option<OnceFn>)`
  - In `DualPlayer`, `HeadsetOnly` plays only the headset sink. With no headset it calls `warn("Sem fone configurado: o teste só toca no fone, nada foi para o jogo.")` once per item, plays nothing, and still runs `on_start` and `on_done`.
- Produces in `pipeline.rs` (`Synthesizer` already takes a `VoiceSpec` from Task 3; the worker now passes the phrase's profile):
  - `pub enum Input { Speech(Audio), Text(String) }`
  - `Pipeline::submit(&self, input: Input, released_at: Instant, profile: Profile, route: Route)`
  - `Notification::Previewing { en: String }`: sent instead of `Speaking` when the route is `HeadsetOnly`.
- Worker rules:
  - `Input::Text` skips the length check, ASR and the filters.
  - One `EffectChain` per phrase, built at the first non-empty chunk's rate, and skipped when `is_identity()`.
  - `chain.tail()` is appended to the last enqueued chunk only.

- [ ] **Step 1: Write the failing tests**:
  - `output.rs`:
    - `headset_only_never_touches_the_cable`: FakeSinks for both; one HeadsetOnly item; the log holds `headset 1` and no `cable`.
    - `headset_only_without_headset_warns_and_finishes`: there is no headset; the warning starts with "Sem fone" and `done 1` is logged.
    - Update the existing tests to pass `Route::Game`.
  - `pipeline.rs`:
    - `synth_gets_the_profile_voice`: FakeSynth records the `VoiceSpec`; profile Robô → `am_adam`, pitch −4.
    - `route_reaches_the_player`: FakePlayer records the routes.
    - `headset_only_announces_previewing_not_speaking`
    - `text_input_skips_asr`: the translator call count stays 0, and the text is spoken.
    - `echo_tail_only_after_the_last_chunk`: a 2-chunk phrase with echo 1.0; the first chunk's played length == the synth length, and the last chunk's played length > the synth length.
    - `profile_is_snapshotted_at_submit`: submit with Michael, then the caller's profile changes; the synth sees Michael. It is passed by value, so this test documents the contract.
- [ ] **Step 2:** Run `cargo test -p rrt-engine pipeline output`. Expected: FAIL.
- [ ] **Step 3:** Implement. Update the FakePlayer and FakeSynth helpers. The played length is recorded by the FakePlayer.
- [ ] **Step 4:** Run `powershell.exe -NoProfile -File scripts/test-engine.ps1`. Expected: 0 failed. The app crate will not compile until Task 6; that is fine inside this task. Run `cargo build -p rrt-engine`, not the workspace.
- [ ] **Step 5:** Commit `feat(engine): per-phrase profile, effect chain and headset-only route`.

### Task 5: Tap keys (F6)

**Files:**
- Modify: `crates/engine/src/keys.rs`

**Interfaces:**
- Produces:
  - `pub enum KeyEvent { Talk(TalkEvent), Tap(Key) }`
  - `pub struct TapDetector`, with `TapDetector::update(&mut self, down: bool, allowed: bool) -> bool`: true once, on a press that starts while allowed.
  - `KeyPoller::spawn(talk: Key, taps: Vec<Key>, allowed: impl FnMut() -> bool + Send + 'static, on_event: impl FnMut(KeyEvent) + Send + 'static) -> KeyPoller`. `allowed` is only called when some watched key is down, at most once per poll.

- [ ] **Step 1: Write the failing tests**:
  - `tap_fires_once_per_press`: down, down, down → true, false, false; up, then down → true.
  - `tap_outside_game_is_ignored_until_key_up`: down while not allowed → false; still down and now allowed → false; up, then down allowed → true.
  - The existing `TalkController` tests stay unchanged.
- [ ] **Step 2:** Run `cargo test -p rrt-engine keys`. Expected: FAIL.
- [ ] **Step 3:** Implement. Keep `TalkController` as is; the poller loop runs one `TapDetector` per tap key.
- [ ] **Step 4:** Run `cargo test -p rrt-engine`. Expected: pass.
- [ ] **Step 5:** Commit `feat(engine): tap keys alongside the talk key`.

### Task 6: App wiring (commands, events, F6, preview and voice test)

**Files:**
- Modify: `app/src-tauri/src/engine_host.rs`, `app/src-tauri/src/main.rs`
- Modify: `app/src-tauri/capabilities/default.json`: add `core:window:allow-set-size`, so the UI can grow the window for the drawer.
- Modify: `app/src-tauri/tauri.conf.json`: window height 300, still 380 wide and always on top.

**Interfaces:**
- Consumes: everything above.
- **Managed state at setup, before the models load:**
  - `Profiles { path: PathBuf, book: Mutex<ProfileBook> }`.
  - Loaded in `ui_ready`'s thread first. A load error → `engine://fatal`, as with settings.
- **Managed state after startup:** `EngineParts { pipeline: Arc<Pipeline>, recorder: Arc<Recorder> }`, in a `OnceLock`.
- **Commands** (errors are `String` in Portuguese):
  - `get_profiles() -> ProfileBook`
  - `list_voices() -> Vec<String>`
  - `select_profile(index: usize) -> ProfileBook`
  - `save_profile(index: Option<usize>, profile: Profile) -> ProfileBook`
  - `delete_profile(index: usize) -> ProfileBook`
  - `preview_voice(profile: Profile)`: submits `Input::Text("Enemy on the left, let's push together.")` with `HeadsetOnly`.
  - `test_voice_start()`
  - `test_voice_stop(profile: Profile)`: `recorder.stop_after(200 ms)`, then `submit(Input::Speech, …, profile, HeadsetOnly)`.

  Before the engine is ready, the engine commands return "Ainda carregando os modelos…". Every command that changes the book saves it and emits `engine://profiles` (the `ProfileBook`).
- **Keys:** `KeyPoller::spawn(talk_key, vec![profile_key], …)`.
  - `Tap(profile_key)` → `book.next()`, save, emit `engine://profiles`.
  - A save failure → `Notification::Warning("não consegui salvar os perfis: …")`; the switch still applies in memory.
  - T submits `Input::Speech` with a clone of the active profile and `Route::Game`.
- **Warm-up:** with the active profile's `VoiceSpec`.

- [ ] **Step 1:** There are no unit tests here; the logic lives in the engine, Tasks 1–5. Build with `cargo build -p rrt-app --release`. Expected: it builds with no warnings.
- [ ] **Step 2:** Run `powershell.exe -NoProfile -File scripts/test-engine.ps1`. Expected: 0 failed.
- [ ] **Step 3:** Commit `feat(app): profile commands, F6 switching, headset-only preview and voice test`.

### Task 7: UI: profile row and "ajustar efeitos" drawer

**Files:**
- Modify: `app/ui/index.html`, `app/ui/main.js`, `app/ui/style.css`

**Interfaces:**
- Consumes the Task 6 commands and events (`engine://notification`, `engine://fatal`, `engine://profiles`).

**What it shows** (follow `layout-c-v2.html`: colors, cards, `.key` badges, the `.p.sel` highlight, the `.f.on` effect tiles). There is no soundboard yet (stage 3) and no translation toggle yet (stage 3).
- **Main view, 380×300:**
  - the state bar;
  - "Perfil [F6] … ✎ ajustar efeitos" with a 4-column grid of profiles (emoji + name); click = `select_profile`;
  - an "Último envio · 0,49 s" card;
  - the warn line and the fatal box (stage 1 behavior is kept).
- **Drawer, which grows the window to 380×620 with `getCurrentWindow().setSize`:**
  - **header:** "← voltar" and "Perfil <emoji> <name>";
  - **name and emoji** text inputs;
  - **"Voz em inglês" card:** a `<select>` from `list_voices` + "▶ Ouvir" (`preview_voice` with the draft); a speed slider 0.5–2.0, step 0.05, shown as "1,1×";
  - **"Efeitos" card:**
    - a Tom slider −12..12, step 1, shown as "−4"/"+7";
    - 2×2 effect tiles (🤖 Robô, 📻 Rádio, 🔊 Eco, 📢 Megafone); a click toggles the effect on at 70 %;
    - each enabled effect shows its own intensity slider 0–100 %;
  - "🎤 Testar com minha voz": hold it down. mousedown → `test_voice_start`; mouseup or mouseleave → `test_voice_stop(draft)`;
  - "Salvar" (`save_profile`, then back to the main view);
  - "＋ novo perfil", which copies the current one as "Novo perfil", and "Excluir", disabled when only one profile is left;
  - footer note: "Testar e Ouvir tocam só no seu fone, nunca no jogo."
- `Previewing` shows the state "testando no fone", and the "Último envio" card is not updated by it.
- Leaving the drawer without saving discards the draft.

- [ ] **Step 1:** Verify in the in-app browser with a stubbed `window.__TAURI__`, as in stage 1. Serve `app/ui` statically; the stub returns `ProfileBook::defaults()` as JSON and logs invokes.
  - Expected: the 4 profiles render, a click selects one, and the drawer opens with the values of Robô (am_adam, −4, Robô 70 %).
  - Expected: toggling Eco adds a slider; Salvar invokes `save_profile` with the edited draft; holding the test button logs start, then stop.
- [ ] **Step 2:** Build with `cargo build -p rrt-app --release`. Expected: OK.
- [ ] **Step 3:** Commit `feat(ui): profile row and effects drawer`.

### Task 8: Acceptance

- [ ] **Step 1:** Run the benchmark: `cargo run -p rrt-engine --release --bin benchmark` (Michael), 2 runs. Expected: PASSOU, or within the stage 1 noise band (medium ≤ 560). Record it in `docs/superpowers/benchmarks/2026-12-03-rust-etapa1.md` under a new "Stage 2" section.
- [ ] **Step 2:** Run `--profile Esquilo` and `--profile Robô` once each. Informational: record the long-phrase cost of the +7 pitch.
- [ ] **Step 3, owner check:**
  - Ask before launching the app if Rob Run is open: the app opens the CABLE.
  - The owner checks:
    - ▶ Ouvir for each default profile on the headset;
    - Testar com minha voz;
    - F6 in game, switching profiles; teammates or the mic test hear the profile.
  - The owner also confirms FPS (pending from stage 1) and says whether each effect sounds right. If not, the effect parameters are tuned (a Global Constraints change → ledger ruling).
- [ ] **Step 4:** Update the README section "Versão Rust": profiles, F6 and `profiles.toml`. Commit `docs: stage 2 benchmark and README`.
