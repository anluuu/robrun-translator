# Rust Stage 3 (Live Voice and Soundboard) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Two features:
- **Translation toggle.** With translation off, holding T sends the player's own voice live to the game, with the active profile's effects, in ≤ 50 ms.
- **Soundboard.** Sounds go on keys Num1–Num9 and play in the game alongside the voice. Num0 stops. A click in the window previews on the headset only.

**Architecture:**
- **Outputs become mixers.** Each output device (CABLE, headset) gets a `Mixer` that its stream callback renders every period. A mixer has three sources:
  - the translated-voice queue (FIFO clips, as today);
  - one soundboard slot (a new sound replaces the old);
  - a live-voice ring buffer.

  This replaces the blocking `DeviceSink` + `DualPlayer`. A `MixPlayer` keeps implementing the pipeline's `Player` trait. The callbacks for the start and end of a clip run on a small events thread, never on the audio thread. That thread also watches for a stalled device, which replaces the 2 s "STALL" check of `DeviceSink::play`.
- **Live voice.** The mic callback, which today only fills the recording buffer, can also feed a `LiveChain`:
  - a streaming linear resampler (mic rate → CABLE rate);
  - a short-window pitch shifter (spec §6: speed wins over quality for live voice);
  - the profile's `EffectChain` (built in stage 2 to be streaming);
  - a 5 ms fade-in and a 20 ms fade-out.

  The output goes into the CABLE mixer's live ring, and only into the headset's if `monitor_live_voice` is on.
- **Soundboard.** A `SoundBoard` library (`sounds.toml` + `sounds/` in the data dir) decodes mp3/wav/ogg with `symphonia`, downmixes to mono and normalizes loudness when a sound is added. Playing a sound resamples it once per output rate (cached).

**Tech Stack:** as in stage 2, plus **`symphonia`** (new crate, MPL-2.0; features `mp3`, `wav`, `ogg`, `vorbis`, `pcm`). Plan approval covers adding it.

**Spec:** `docs/superpowers/specs/2026-12-03-tradutor-rust-design.md`
- Stage 3 = §11.3.
- See §2 Metas, §3 "Tradução desligada", §6 "Fluxo com tradução desligada" and "Soundboard", and §8 "Nada vai para o jogo sem querer".
- Layout: `.superpowers/brainstorm/layout-c-v2.html`, left window: the toggle card, the soundboard grid, "■ Parar (Num0)" and "tocando: … · também no seu fone".

## Global Constraints

**Code and anti-cheat**
- Code, identifiers, comments and commits are in English. UI text is in PT-BR.
- Edit source with Edit/Write or `[IO.File]` (UTF-8, no BOM). Files may have CRLF after a checkout, so prefer the Edit tool.
- Anti-cheat as before:
  - keys are read only;
  - no `SendInput`;
  - no handle to the game process.
- Tests never open the CABLE device.

**Never into the game by accident** (spec §8)
- Live voice reaches the CABLE only while T is held with the game focused. Release or focus loss → fade out over 20 ms, then nothing.
- Soundboard keys work only with the game focused. A click on a sound in the window plays on the headset only.
- Previews and tests (stage 2) stay `HeadsetOnly`.

**Translation toggle**
- On by default at every start; not saved (a friend opening the app always gets the translator).
- Changed only from the window. The spec gives it no key.

**Live voice** (spec §6, §9)
- Latency ≤ 50 ms, from the mic block arriving to its samples being written into the CABLE output buffer.
- The live ring holds at most 30 ms. Above that the oldest samples are dropped, so clock drift between mic and CABLE never builds up delay.
- Pitch: granular delay-line shifter, two taps crossfaded with a Hann window, window 25 ms; bypassed at pitch 0.
- Effects: the active profile's `EffectChain`, streaming. Echo tail: whatever is in the delay line at release fades out with the 20 ms fade; there is no 2 s tail for live voice.
- Monitoring on the headset: off by default (`monitor_live_voice = false` in settings.toml).

**Soundboard** (spec §6)
- At most 9 sounds, keys Num1–Num9 assigned in order (first free key). `stop_sound_key` = `"Num0"`.
- Formats: mp3, wav, ogg. Each sound is limited to 30 s; longer files are cut, with a warning.
- Loudness: normalized to −16 dBFS RMS, with the peak limited to 0.9.
- Files are copied into `<data>/sounds/` (the user's original can move). Each entry has name (file stem, max 20 chars), emoji (default 🔊), file and key.
- A new sound interrupts the one playing. It plays on the CABLE (volume `cable_volume`) and the headset (`headset_volume`), and does not need T.
- Translated voice, sound and live voice are summed in the mixer; the sum is limited to [−1, 1].

**Build and branch**
- Branch `live-soundboard` from `main`.
- `CARGO_TARGET_DIR` and `RRT_DATA_DIR` as before.
- Tests: `powershell.exe -NoProfile -File scripts/test-engine.ps1 [-Gpu]`.
- §9 targets for translated voice are unchanged. Check them with an interleaved A/B against `main`, as in stage 2, because the game's GPU load varies.

## Review Focus

1. **The game loses focus, or T is released, while live voice is running.** The CABLE gets a fade to silence within 20 ms and then nothing, even if the mic keeps sending blocks. (Tests in Tasks 4 and 7.)
2. **The mic and CABLE clocks drift during a long hold** (2 min of talking). Live latency must stay bounded: the ring never holds more than 30 ms. (Test in Task 2.)
3. **A broken, unsupported, empty or huge sound file is dragged in.** Clear PT-BR error, nothing added, no crash. A 10-minute mp3 is cut to 30 s with a warning. (Test in Task 5.)
4. **The headset vanishes while a sound or a translated phrase is playing.**
   - The CABLE keeps playing; the headset is dropped with one warning.
   - Queued phrases still finish, so the UI returns to "pronto".
   - A CABLE stall finishes its phrases too and warns "CABLE falhou".

   (Tests in Task 3.)
5. **A sound added at 44.1 kHz plays on a 48 kHz device.** Correct duration and pitch. A sound and a translated phrase at the same time are both heard (summed), not queued. (Tests in Tasks 2 and 3.)

---

### Task 1: Live pitch shifter

**Files:**
- Create: `crates/engine/src/pitch.rs`
- Modify: `crates/engine/src/lib.rs`

**Interfaces:**
- `pub struct PitchShifter`
- `PitchShifter::new(semitones: i32, rate: u32) -> PitchShifter`
- `process(&mut self, samples: &mut [f32])`: in place, streaming.
- `latency_samples(&self) -> usize`

- [ ] **Step 1: Write the failing tests**
  - `zero_semitones_is_identity`: exact.
  - `up_an_octave_doubles_a_sine`: 220 Hz in, +12; over the second half of 1 s at 48 kHz, Goertzel at 440 Hz is ≥ 4× the level at 220 Hz.
  - `down_an_octave_halves_a_sine`: 440 Hz, −12 → 220 Hz dominant, same check.
  - `latency_fits_the_live_budget`: `latency_samples() ≤ 0.03·rate` for every pitch in −12..=12.
  - `chunked_equals_one_shot`: blocks of 480 vs one call, within 1e-5.
  - `output_stays_bounded`: a full-scale square → |y| ≤ 1.0.
- [ ] **Step 2:** Run `cargo test -p rrt-engine --lib pitch`. Expected: FAIL (compile).
- [ ] **Step 3:** Implement:
  - a delay line of `2 × window`;
  - two read taps half a window apart, moving at rate `2^(st/12)` relative to the writer;
  - each tap weighted by a Hann envelope of its phase, so the taps crossfade.
- [ ] **Step 4:** Run `scripts/test-engine.ps1`. Expected: 0 failed.
- [ ] **Step 5:** Commit `feat(engine): short-window pitch shifter for live voice`.

### Task 2: Mixer core (no devices)

**Files:**
- Create: `crates/engine/src/mixer.rs`
- Modify: `crates/engine/src/lib.rs`

**Interfaces (pure, testable):**
- `pub type ClipId = u64`
- `pub enum MixEvent { Started(ClipId), Finished(ClipId), SoundProgress { name: String, played: f32 /*0..1*/ }, SoundEnded }`
- `pub struct MixerCore`, built with `MixerCore::new(rate: u32, volume: f32)`, with these methods:
  - `push_voice(&mut self, id: ClipId, samples: Vec<f32>)`: already at `rate`. FIFO; plays one after another.
  - `play_sound(&mut self, name: String, samples: Arc<Vec<f32>>)`: replaces the current sound.
  - `stop_sound(&mut self)`
  - `drop_all(&mut self) -> Vec<ClipId>`: queued and playing voice IDs, used when the device dies.
  - `render(&mut self, out: &mut [f32], live: &mut impl FnMut(&mut [f32]) -> usize, events: &mut Vec<MixEvent>)`:
    - sums the voice, the sound and the live samples pulled by `live`;
    - multiplies by `volume`, clamps to [−1, 1];
    - pushes the events produced during this period;
    - `SoundProgress` at most every 100 ms of rendered audio.
- `pub struct LiveRing` wraps a ringbuf `HeapRb<f32>`:
  - `LiveRing::new(rate) -> (LiveProducer, LiveConsumer)`
  - `LiveProducer::push(&mut self, samples: &[f32])`: if more than 30 ms would be queued, drops the oldest samples to make room.
  - `LiveConsumer::pull(&mut self, out: &mut [f32]) -> usize`

- [ ] **Step 1: Write the failing tests**
  - `voice_clips_play_in_order_with_start_and_finish_events`
  - `sound_and_voice_are_summed`: voice 0.25 + sound 0.5 → 0.75 per sample, times the volume.
  - `new_sound_replaces_the_playing_one`, `stop_sound_silences_and_reports_ended`
  - `sum_is_limited_to_full_scale`: voice 0.9 + sound 0.9 → 1.0.
  - `progress_is_reported_about_every_100ms`: a 1 s sound rendered in 10 ms periods → 9–11 progress events, played increasing to ≥ 0.9, then `SoundEnded`.
  - `live_ring_never_holds_more_than_30ms`: push 2 s of samples in 10 ms blocks while pulling 9.9 ms per period (a clock 1 % slow); after every push, queued ≤ `0.03·rate` samples.
  - `drop_all_returns_every_pending_voice_clip`
  - `silence_when_nothing_plays`
- [ ] **Step 2:** Run `cargo test -p rrt-engine --lib mixer`. Expected: FAIL.
- [ ] **Step 3:** Implement. `MixerCore` does no allocation in `render` beyond the event Vec the caller reuses.
- [ ] **Step 4:** Run the suite. Expected: 0 failed.
- [ ] **Step 5:** Commit `feat(engine): mixer core for voice, sound and live audio`.

### Task 3: Mixer outputs and MixPlayer (replaces DeviceSink/DualPlayer)

**Files:**
- Modify: `crates/engine/src/output.rs` (rewrite)
- Modify: `crates/engine/src/pipeline.rs` (only if the `Player` trait signature changes; it should not)

**Interfaces:**
- `pub struct MixerOutput`
  - `MixerOutput::open(device: &str, volume: f32) -> Result<MixerOutput, EngineError>`: a cpal stream whose callback locks `Arc<Mutex<MixerCore>>` with `try_lock`; if that fails it writes silence. Also stores `last_render: AtomicU64`, a fatal-error flag (via `stream_error_is_fatal`) and a `LiveConsumer`.
  - `rate(&self) -> u32`
  - `live_producer(&self) -> LiveProducer`: taken once.
- `pub trait OutputSide: Send + Sync`, implemented by `MixerOutput` and by a test fake:
  - `fn rate(&self) -> u32`
  - `fn with_core(&self, f: &mut dyn FnMut(&mut MixerCore))`
  - `fn alive(&self) -> bool`
  - `fn take_events(&self) -> Vec<MixEvent>`
- `pub struct MixPlayer`:
  - `MixPlayer::new(cable: Arc<dyn OutputSide>, headset: Option<Arc<dyn OutputSide>>, warn: impl Fn(String) + Send + Sync + 'static, on_sound: impl Fn(SoundState) + Send + Sync + 'static) -> MixPlayer`
  - implements `Player`. It resamples each clip once per side (`resample`) and keeps a table `ClipId → (on_start, on_done, sides pending)`:
    - `on_start` fires on the first `Started` from any side;
    - `on_done` fires when every side the clip went to has sent `Finished` or was dropped.
  - `play_sound(&self, name: &str, samples: Arc<Vec<f32>>, rate: u32, route: Route)` and `stop_sound(&self)`. Raw samples rather than Task 5's `Sound`, so this task does not depend on a later one. Each side's resampled copy is cached by `(name, side rate)`.
  - `SoundState { playing: Option<String>, progress: f32 }` goes to `on_sound`.
- **Events thread:** every 20 ms it drains the events of each side and runs the callbacks. Stall watchdog: if a side has pending clips and `!alive()`, or no render for 2 s, it is dropped:
  - headset → warning "Fone falhou: … Seguindo só no CABLE." for a Game route, "…nada foi para o jogo" for HeadsetOnly; the headset stays dropped;
  - CABLE → "CABLE falhou: …", and the CABLE side is marked dead.
- `HeadsetOnly` with no headset → warning "Sem fone configurado…", sent once per phrase, not once per chunk; callbacks still run.

- [ ] **Step 1: Write the failing tests** with a `FakeSide` (a `MixerCore` rendered by the test):
  - **ported from stage 2:** `plays_in_order_and_calls_callbacks`, `plays_on_both_outputs`, `headset_only_never_touches_the_cable`, `headset_only_without_headset_warns_and_finishes`, `headset_failure_keeps_cable_and_warns_once`, `cable_failure_warns_and_still_finishes`;
  - **new:**
    - `resampled_once_per_side`: a 24 kHz clip on a 48 kHz side has 2× the samples, and its duration is kept;
    - `sound_at_44k1_keeps_its_duration_on_48k`;
    - `sound_and_phrase_play_together`;
    - `stalled_side_finishes_its_phrases`.
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3:** Implement. Delete `DeviceSink`, `Sink`, `DualPlayer` and their tests. Keep `beep_on_headset` (ignored), rewritten on `MixerOutput` + `MixerCore::play_sound`, still headset only.
- [ ] **Step 4:** Run `scripts/test-engine.ps1 -Gpu`. Expected: 0 failed. The beep test still opens only the headset.
- [ ] **Step 5:** Commit `feat(engine): mixing outputs replace the blocking sinks`.

### Task 4: Live chain on the mic

**Files:**
- Create: `crates/engine/src/live.rs`
- Modify: `crates/engine/src/recorder.rs` (hook in the input callback)

**Interfaces:**
- `pub struct LiveChain`
  - `LiveChain::new(in_rate: u32, out_rate: u32, profile: &Profile, cable: LiveProducer, monitor: Option<LiveProducer>) -> LiveChain`
  - `feed(&mut self, mono: &[f32])`: resample (streaming linear, keeping its phase), then pitch (Task 1), then `EffectChain` (stage 2), then fade, then push.
  - `release(&mut self)`: starts the 20 ms fade-out; once it is done, `finished()` is true and `feed` pushes nothing.
- `Recorder::set_live(&self, chain: Option<LiveChain>)`: the input callback feeds it when present, using `try_lock` (the audio thread never waits). It is dropped once `finished()`.
- `Recorder::release_live(&self)`
- `Recorder::rate(&self) -> u32`

- [ ] **Step 1: Write the failing tests**
  - `fade_in_starts_from_silence`: the first sample is 0 and amplitude reaches the input level by 5 ms.
  - `release_fades_to_silence_within_20ms_then_nothing`: after `release()`, the pushed samples decay to 0 within 0.02·rate, then `feed` pushes nothing more.
  - `resampler_keeps_rate_across_blocks`: 1 s at 44.1 kHz fed in 441-sample blocks → 48 000 ± 2 samples pushed.
  - `monitor_gets_nothing_when_off`
  - `profile_effects_apply_live`: with the Robô profile, the output differs from the input; with Michael at pitch 0 and no effects, only resampling and fades.
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3:** Implement. The Recorder holds `live: Arc<Mutex<Option<LiveChain>>>`.
- [ ] **Step 4:** Run the suite. Expected: 0 failed.
- [ ] **Step 5:** Commit `feat(engine): live voice chain fed from the mic`.

### Task 5: Soundboard library

**Files:**
- Create: `crates/engine/src/sounds.rs`
- Modify: `crates/engine/Cargo.toml` (`symphonia = { version = "0.5", default-features = false, features = ["mp3", "wav", "ogg", "vorbis", "pcm"] }`, or the current major; record the resolved version in the ledger)
- Modify: `crates/engine/src/paths.rs` (`sounds_dir()`, `sounds_file()`)
- Create: `tests/fixtures/sound_440_44k1.wav`, generated by the test helper rather than committed, if simpler.

**Interfaces:**
- `pub struct SoundEntry { pub name: String, pub emoji: String, pub file: String, pub key: String }`
- `pub struct SoundBoard { pub sounds: Vec<SoundEntry> }`
  - `load(path)` / `save(path)`: same rules as `ProfileBook`.
  - `add(&mut self, dir: &DataDir, source: &Path, reserved: &[Key]) -> Result<(usize, Option<String /*warning*/>), EngineError>`: decodes first, so a bad file adds nothing; copies the file; assigns the first free key in Num1..Num9 that is neither used by another sound nor in `reserved` (the talk, profile and stop keys).
  - `remove(&mut self, dir: &DataDir, index: usize)`: deletes the copied file.
  - `key_for(&self, key: Key) -> Option<usize>`
- `pub struct Sound { pub name: String, pub samples: Arc<Vec<f32>>, pub rate: u32 }`
  - `pub fn decode_sound(path: &Path) -> Result<(Sound, Option<String>), EngineError>`: mono, normalized, cut to 30 s with a warning.

- [ ] **Step 1: Write the failing tests** (wav fixtures written with `hound`):
  - `decodes_wav_to_mono_normalized`: a stereo sine at −30 dBFS → mono with RMS ≈ −16 dBFS ±1 dB, and peak ≤ 0.9.
  - `long_file_is_cut_to_30s_with_a_warning`
  - `garbage_file_is_a_clear_error_and_adds_nothing`: random bytes named x.mp3 → `Err` whose message contains the file name; the board is unchanged, and `sounds/` has no new file.
  - `empty_or_silent_file_is_an_error`
  - `add_assigns_first_free_key_and_copies_the_file`
  - `tenth_sound_is_refused`
  - `remove_deletes_the_copy_and_frees_the_key`
  - `missing_sounds_file_is_an_empty_board`
  - `mp3_decodes`, ignored unless a fixture mp3 exists: decode `%RRT_DATA_DIR%/test.mp3` if present. Python's TTS outputs or any short mp3 will do; record whether it ran.
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3:** Implement with symphonia's probe + decoder loop.
- [ ] **Step 4:** Run the suite. Expected: 0 failed.
- [ ] **Step 5:** Commit `feat(engine): soundboard library (decode, normalize, keys)`.

### Task 6: Settings and key dispatch

**Files:**
- Modify: `crates/engine/src/settings.rs`: `stop_sound_key` (default `"Num0"`) and `monitor_live_voice` (default false). `talk_key`, `profile_key` and `stop_sound_key` must all be different.
- Modify: `crates/engine/src/keys.rs`: `pub enum Action { Profile, StopSound, Sound(usize) }`, and `pub fn action_for(key: Key, settings_keys: &ActionKeys, board: &SoundBoard) -> Option<Action>`, where `ActionKeys { profile: Key, stop_sound: Key }`.

- [ ] **Step 1: Write the failing tests**
  - `stop_sound_key_defaults_to_num0`, `duplicate_action_keys_are_errors`
  - `action_for_maps_profile_stop_and_sounds`
  - `sound_key_without_a_sound_does_nothing`
  - `sound_key_equal_to_an_action_key_is_skipped`: with `profile_key = "Num1"`, the first added sound gets Num2 (through Task 5's `reserved`).
- [ ] **Step 2:** Run the tests. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the suite. Expected: 0 failed.
- [ ] **Step 5:** Commit `feat(engine): sound and stop keys`.

### Task 7: App wiring

**Files:**
- Modify: `app/src-tauri/src/engine_host.rs`, `app/src-tauri/src/main.rs`

**Behavior:**
- **State:**
  - `AppState` gains `translation_on: AtomicBool` (true) and `sounds: Mutex<SoundBoard>` + decoded cache `HashMap<String, Sound>`, loaded at startup. A sound that fails to decode at startup gives a warning, and that sound is skipped.
  - `EngineParts` gains `player: Arc<MixPlayer>`.
- **T pressed (game focused):**
  - translation on → stage 2 behavior;
  - translation off → build a `LiveChain` from the active profile, with cable `LiveProducer` and the monitor producer if the setting is on. Then `recorder.set_live(Some(..))` and notify `Notification::Live`.
- **T released, or focus lost (`TalkEvent::Released`):** translation off → `recorder.release_live()`, then `Ready`.
- **Taps (game focused):**
  - `Action::Sound(i)` → `player.play_sound(&sound.name, sound.samples.clone(), sound.rate, Route::Game)`
  - `Action::StopSound` → `player.stop_sound()`
  - `Action::Profile` → stage 2.
- **Commands:**
  - `set_translation(on: bool) -> bool`: refused while T is held; the UI shows the error.
  - `get_sounds() -> Vec<SoundEntry>`
  - `add_sound(path: String) -> Vec<SoundEntry>`: warning → `Notification::Warning`.
  - `remove_sound(index) -> Vec<SoundEntry>`
  - `preview_sound(index)`: `Route::HeadsetOnly`.
  - `stop_sound()`
  - `get_translation() -> bool`
- **Events:** `engine://sound` (`SoundState`, from `MixPlayer`'s `on_sound`) and `engine://sounds` (the list after a change).
- **Notification:** add `Live` ("ao vivo") to the engine's `Notification` enum, with a JSON tag test in `pipeline.rs`.

- [ ] **Step 1:** Run the engine test for `Notification::Live` JSON (RED→GREEN in pipeline.rs), then build with `cargo build -p rrt-app --release`. Expected: no warnings.
- [ ] **Step 2:** Run `scripts/test-engine.ps1`. Expected: 0 failed.
- [ ] **Step 3:** Commit `feat(app): translation toggle, live voice on T, soundboard keys and commands`.

### Task 8: UI: toggle and soundboard

**Files:**
- Modify: `app/ui/index.html`, `main.js`, `style.css`

**What it shows** (layout-c-v2 left window). Main view, height ≈ 560 + 100 per extra row of sounds:
- **toggle card:**
  - title "Tradução PT→EN", with a subtitle "ligada: fala em inglês" when on, "desligada = sua voz com efeitos" when off, plus a T badge;
  - a click → `set_translation`.
- **profile row:** stage 2.
- **"Soundboard" grid:**
  - 3 per row; each button shows the emoji, the name and its key badge; click → `preview_sound` (fone);
  - the playing sound gets the `.playing` border and a progress bar from `engine://sound`;
  - a small "✕" on hover → `remove_sound`;
  - the last tile is "＋ arrastar um .mp3": dropping files anywhere on the window (Tauri webview drag-drop event) → `add_sound` for each path; clicking it shows a hint "arraste o arquivo para cá".
- **under the grid:** "tocando: Nome · também no seu fone" (or "—") and a "■ Parar [Num0]" button → `stop_sound`;
- **"Último envio" card:** stage 2.
- **state:** `Live` → "ao vivo", orange dot.

- [ ] **Step 1:** Verify in the in-app browser with the stubbed `__TAURI__` harness, as in stage 2. Serve it from the scratchpad with a temporary `.claude/launch.json` (delete it afterwards).
  - Expected: the toggle switches its subtitle and invokes `set_translation`.
  - Expected: 2 stub sounds render with Num1/Num2, a click invokes `preview_sound`, and a fake `engine://sound` event shows the progress bar and "tocando".
  - Expected: Parar invokes `stop_sound`; the ✕ invokes `remove_sound`; the drawer still works.
- [ ] **Step 2:** Build with `cargo build -p rrt-app --release`. Expected: OK.
- [ ] **Step 3:** Commit `feat(ui): translation toggle and soundboard`.

### Task 9: Acceptance

- [ ] **Step 1:** Add an `#[ignore = "audio"]` test, `live_latency_on_headset`. It opens the mic and the **headset** (never the CABLE) and runs a `LiveChain` into a `MixerOutput` for 3 s. Timestamps are taken when each mic block arrives and when the mixer renders its first sample. Expected: median ≤ 50 ms, max ≤ 70 ms; record the numbers.
- [ ] **Step 2:** Run the A/B benchmark main vs branch, 2 runs each, alternating. Expected: the branch is not slower; record it in the results doc under "Stage 3".
- [ ] **Step 3, owner check:**
  - Ask before launching the app if Rob Run is open.
  - The owner checks:
    - with translation off, T in game → teammates hear the live voice with the profile's effects; the delay feels immediate; releasing T cuts cleanly;
    - two sounds added by dragging, Num1/Num2 in game, Num0 stops, a click previews on the headset only;
    - a sound plus a translated phrase together;
    - FPS.
- [ ] **Step 4:** Update the README ("Versão Rust": toggle, soundboard, keys, `sounds.toml`). Commit `docs: stage 3 benchmark and README`.
