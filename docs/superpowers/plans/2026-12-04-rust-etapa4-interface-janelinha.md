# Rust Stage 4 (Full UI and In-Game Status Window) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every setting changes from the window, live, even mid-match. F7 brings the window over the game and Esc/F7 sends it back. A small status window appears over the game only when something happens, then disappears.

**Architecture:**
- **Live settings.** Every piece that today reads `Settings` once at start gets a shared handle the app can update:
  - keys: `SharedKey` (talk, profile, summon), plus the existing `TapKeys`;
  - focus: `FocusRule` (only-when-focused + exe name), read by `FocusWatcher`;
  - pipeline: `Pipeline::set_config`, and a shared glossary hint;
  - recorder: `Recorder::set_max_s`;
  - volumes: `MixPlayer::set_volumes`.
- **Devices are swapped, models are not.** New mic/outputs are opened first, outside any lock. Then they are swapped in: `MixPlayer::replace_outputs` finishes what was playing on the old outputs, and the app swaps its `Arc<Recorder>` and live sinks under a short lock. If anything fails to open, nothing changes and the window says why.
- **Status window.** An `OverlayModel` in the engine (pure, tested) decides what to show and when to hide. An app thread feeds it notifications, profile changes and focus every 100 ms, and shows/hides a second Tauri window (`overlay`): borderless, transparent, always on top, click-through, never focused, not in the taskbar.

**Tech Stack:** as in stage 3. No new crates. Tauri window APIs (`show`, `hide`, `set_focus`, `set_always_on_top`, `set_ignore_cursor_events`, `set_position`) and `windows` crate calls already used for focus.

**Spec:** `docs/superpowers/specs/2026-12-04-rust-etapa4-interface-janelinha-design.md` (approved), parent spec `docs/superpowers/specs/2026-12-03-tradutor-rust-design.md` (§4 anti-cheat, §7 UI, §8).

## Global Constraints

- Code, identifiers, comments and commits in English. UI in PT-BR. Edit source with Edit/Write or `[IO.File]` (UTF-8, no BOM), never Get-Content/Set-Content.
- Anti-cheat: keys are only read (`GetAsyncKeyState`); never `SendInput`, never simulate Alt, never `AttachThreadInput` with the game's thread, never a handle to the game process, never call anything on the game's window. `RegisterHotKey` **only after the owner approves it in chat** (Task 1 fallback).
- Tests never open the CABLE. Never launch the app while the game is open without the owner's OK.
- The key thread never waits: it reads shared values with `try_lock` or atomics; anything slow runs on another thread.
- A refused change changes nothing and says why in PT-BR, in the warn line.
- Device change refused while T is held: `"Solte o T antes de trocar."`.
- Defaults (author's call, owner did not object): summon key `F7`; overlay top-right; phrase 3 s, profile 2 s, ignored 3 s, error/warning 8 s; soundboard sounds not shown on the overlay.
- Tests: `powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/test-engine.ps1` (`-Gpu` for the GPU tests). App build: `. .\scripts\rust-env.ps1; cargo build -p rrt-app --release` (never without `rust-env.ps1`: it sets `CARGO_TARGET_DIR` outside OneDrive).
- Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **Device change while a phrase or sound is playing:** the phrase still finishes (state returns to "pronto"), nothing hangs on "enviando". Test `replacing_outputs_finishes_what_was_playing` (Task 5).
2. **New device fails to open:** the old devices keep working and the window says which device failed. Test `failed_reopen_keeps_the_old_audio` (Task 7, via `AudioSwap::prepare` returning `Err` before any swap).
3. **A settings key that collides** with a sound key, the stop key, or another settings key is refused with who owns it. Tests in Tasks 2 and 6.
4. **Overlay stuck on "gravando…"** if a Ready never arrives (focus loss mid-hold, crash in the pipeline): it hides after 25 s at most. Test `sticky_states_give_up_after_25_s` (Task 8).
5. **Overlay steals focus or clicks** from the game: checked by hand in Task 9 (foreground window unchanged after `show`, clicks reach the window below).

---

### Task 1: Summon key — spike with the owner

**Files:**
- Modify: `crates/engine/src/settings.rs` (field `summon_key`)
- Modify: `app/src-tauri/src/engine_host.rs` (tap → show window; `hide_main` command)
- Modify: `app/src-tauri/src/main.rs`, `app/src-tauri/tauri.conf.json` (`alwaysOnTop: false`)
- Modify: `app/ui/main.js` (Esc / summon key hides)

**Interfaces:**
- Produces: `Settings.summon_key: String` (default `"F7"`), included in `named_keys()` (label `"chamar a janela"` in `reserved_keys()`); command `hide_main()`.

- [ ] **Step 1: Failing test** in `settings.rs`:

```rust
#[test]
fn summon_key_defaults_to_f7_and_is_reserved() {
    let s = Settings::default();
    assert_eq!(s.summon_key, "F7");
    assert!(s.reserved_keys().contains(&(crate::keys::Key::parse("F7").unwrap(), "chamar a janela")));
    let d = tempfile::tempdir().unwrap();
    let e = Settings::load(&write(&d, "summon_key = \"T\"\n")).unwrap_err();
    assert!(e.to_string().contains("summon_key"), "{e}");
}
```

- [ ] **Step 2:** run, expect a compile failure (no field).
- [ ] **Step 3:** add the field and the label; the duplicate-key message lists `talk_key, profile_key, summon_key`.
- [ ] **Step 4:** run, expect PASS.
- [ ] **Step 5: App.** The summon key joins the watched taps (`watched_taps`). Its tap (game focused, via the existing `allowed`) runs on the `key-taps` thread: `main.show()`, `main.unminimize()`, `main.set_always_on_top(true)`, `main.set_focus()`. Command `hide_main` does `set_always_on_top(false)` then `hide()`; the window's JS calls it on `keydown` Escape when no key capture is active (the summon key itself is added in Task 10, once the window knows the settings). Window config: `alwaysOnTop: false`.
- [ ] **Step 6: Owner check (stop here and ask the owner to run it).** With Rob Run open in borderless window, the owner presses F7, then Esc. Record in the ledger which of these happened:
  - A. window comes to the front **with keyboard focus** (typing Esc hides it): done, keep.
  - B. window shows on top but **without focus** (needs a click first): ask the owner if that is acceptable. If yes, keep and note it.
  - C. nothing shows / only the taskbar flashes: **stop and ask the owner** whether to register only the summon key with `RegisterHotKey` (the game no longer receives that key). Implement only after a yes, as a follow-up step in this task with the hotkey owned by the `key-taps` thread's message loop, and the read-only tap for that key removed.
- [ ] **Step 7: Commit** `feat: F7 brings the window over the game, Esc sends it back`.

### Task 2: Settings are saved by the app

**Files:**
- Modify: `crates/engine/src/settings.rs`
- Modify: `crates/engine/src/sounds.rs` (`owner_of`)

**Interfaces:**
- Produces:
  - `Settings.use_headset: bool` (default `true`; `false` = no headset at all, even if `headset` is set).
  - `pub fn Settings::validate(&self) -> Result<(), EngineError>` (now public). New rule: with `use_headset`, a non-empty `headset` equal to `cable` (trimmed, case-insensitive) is refused: `"o fone não pode ser o CABLE: o som de teste iria para o jogo"`.
  - `pub fn Settings::save(&self, path: &Path) -> Result<(), EngineError>` (tmp + rename, like `SoundBoard::save`).
  - `pub fn Settings::check_keys_free(&self, board: &SoundBoard) -> Result<(), EngineError>` — every settings key must not be a sound key or the stop key; message names the owner via `owner_of`.
  - `pub fn SoundBoard::owner_of(&self, key: Key) -> Option<String>` → `Some("parar o som")` or `Some("\"Buzina\"")`.
  - `pub fn Settings::audio_differs(&self, other: &Settings) -> bool` — true if `mic`, `cable`, `headset`, `use_headset` or `monitor_live_voice` differ.

- [ ] **Step 1: Failing tests:**

```rust
#[test]
fn save_round_trips_and_writes_what_load_reads() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("settings.toml");
    let s = Settings { mic: "fifine".into(), summon_key: "F8".into(), use_headset: false, ..Settings::default() };
    s.save(&path).unwrap();
    assert_eq!(Settings::load(&path).unwrap(), s);
}

#[test]
fn settings_keys_must_be_free_on_the_soundboard() {
    // board with stop_key "Num0" and sound "Buzina" on "1"
    let s = Settings { profile_key: "1".into(), ..Settings::default() };
    assert!(s.check_keys_free(&board).unwrap_err().to_string().contains("Buzina"));
    let s = Settings { summon_key: "Num0".into(), ..Settings::default() };
    assert!(s.check_keys_free(&board).unwrap_err().to_string().contains("parar o som"));
    assert!(Settings::default().check_keys_free(&board).is_ok());
}

#[test]
fn only_device_fields_count_as_an_audio_change() {
    let a = Settings::default();
    assert!(!a.audio_differs(&Settings { cable_volume: 0.5, talk_key: "Y".into(), ..a.clone() }));
    assert!(a.audio_differs(&Settings { headset: "HyperX".into(), ..a.clone() }));
    assert!(a.audio_differs(&Settings { use_headset: false, ..a.clone() }));
    assert!(a.audio_differs(&Settings { monitor_live_voice: true, ..a.clone() }));
}
```

  plus `headset_equal_to_cable_is_refused` (`headset = "cable input"`, `cable = "CABLE Input"` → error mentioning `CABLE`; with `use_headset = false` it loads), and in `sounds.rs`: `owner_of_names_the_sound_or_stopping`.
- [ ] **Step 2:** run, expect compile failures.
- [ ] **Step 3:** implement. `resolve_all` returns `headset: Err(EngineError::Device("fone desligado nas configurações"))` when `use_headset` is false, and the app does not warn for that case.
- [ ] **Step 4:** run, expect PASS.
- [ ] **Step 5: Commit** `feat(engine): settings can be saved and checked against the soundboard`.

### Task 3: Keys and focus follow the settings

**Files:**
- Modify: `crates/engine/src/keys.rs`, `crates/engine/src/focus.rs`

**Interfaces:**
- Produces:
  - `#[derive(Clone)] pub struct SharedKey(Arc<AtomicI32>)` with `new(Key)`, `get() -> Key`, `set(Key)`.
  - `KeyPoller::spawn(talk: SharedKey, taps: TapKeys, allowed, on_event)` — a talk key change applies on the next poll; if the old talk key was held, the poller emits `Released` first (so a hold never outlives its key).
  - `pub struct FocusRule` with `new(only_when_focused: bool, process: &str)`, `set(&self, only_when_focused: bool, process: &str)`, `only_when_focused(&self) -> bool`. Internally a `Mutex<String>` + `AtomicU64` generation.
  - `pub enum Foreground { Game, App, Other, None }`.
  - `FocusWatcher::new(rule: Arc<FocusRule>)`; `foreground(&mut self) -> Foreground` (`App` = pid equals `std::process::id()`); `game_focused()` = `foreground() == Game`; re-checks the name when the pid **or the rule's generation** changed.
  - `pub fn FocusRule::allows(&self, fg: Foreground) -> bool` = `fg == Game || !only_when_focused`. (Used by keys with any foreground, and by the overlay with `fg != App`.)

- [ ] **Step 1: Failing tests** (pure, no Windows calls):

```rust
#[test]
fn changing_the_talk_key_releases_a_hold_on_the_old_one() {
    let mut c = TalkController::new();
    let t = Instant::now();
    assert_eq!(c.update(true, true, t), Some(TalkEvent::Pressed));
    assert!(matches!(c.key_changed(t), Some(TalkEvent::Released(_))));
    assert_eq!(c.update(true, true, t), None, "new key already down: wait for it to go up");
    assert_eq!(c.update(false, true, t), None);
    assert_eq!(c.update(true, true, t), Some(TalkEvent::Pressed));
}

#[test]
fn shared_key_hands_over_the_new_key() {
    let k = SharedKey::new(Key::parse("T").unwrap());
    let other = k.clone();
    other.set(Key::parse("Y").unwrap());
    assert_eq!(k.get(), Key::parse("Y").unwrap());
}

#[test]
fn focus_rule_allows_any_window_when_not_limited() {
    let rule = FocusRule::new(true, "ROB RUN.exe");
    assert!(rule.allows(Foreground::Game));
    assert!(!rule.allows(Foreground::Other));
    rule.set(false, "ROB RUN.exe");
    assert!(rule.allows(Foreground::Other));
}

#[test]
fn rule_change_bumps_the_generation() { /* generation() differs after set */ }
```

  `TalkController::key_changed(&mut self, now: Instant) -> Option<TalkEvent>`: releases a hold and blocks until the (new) key is seen up. The poller calls it when `SharedKey::get()` differs from the key it polled last time.
- [ ] **Step 2:** run, expect compile failures.
- [ ] **Step 3:** implement; update `engine_host.rs` callers so the app still builds (talk key from `SharedKey`, `FocusWatcher::new(Arc<FocusRule>)`, `allowed = rule.allows(watcher.foreground())` — `App` counts as not allowed only when the rule is limited, as today).
- [ ] **Step 4:** run the suite, expect PASS; `cargo check -p rrt-app` clean.
- [ ] **Step 5: Commit** `feat(engine): talk key and focus rule can change while running`.

### Task 4: Pipeline, recorder and volumes follow the settings

**Files:**
- Modify: `crates/engine/src/pipeline.rs`, `crates/engine/src/recorder.rs`, `crates/engine/src/output.rs`, `crates/engine/src/mixer.rs`

**Interfaces:**
- Produces:
  - `pub type SharedHint = Arc<Mutex<Option<String>>>`; `impl Translator for (Asr, SharedHint)` (replaces `(Asr, Option<String>)`; reads the hint per phrase).
  - `Pipeline::set_config(&self, cfg: PipelineConfig)` — applies from the next job.
  - `RecordBuffer::set_max_s(&mut self, max_s: f32)`, `Recorder::set_max_s(&self, max_s: f32)` — a take already running keeps its old limit.
  - `MixerCore::set_volume(&mut self, volume: f32)`; `MixPlayer::set_volumes(&self, cable: f32, headset: f32)`.

- [ ] **Step 1: Failing tests:** `config_change_applies_to_the_next_phrase` (pipeline with FakeTranslator returning 0.3 s of speech: with `min_speech_s 0.4` → Ignored TooShort; after `set_config(min_speech_s: 0.2)` → Speaking), `max_s_change_keeps_the_running_take` (RecordBuffer), `set_volumes_scales_the_next_render` (FakeSide cores: render a 1.0 clip at volume 0.5 → peak 0.5).
- [ ] **Step 2:** run, expect FAIL.
- [ ] **Step 3:** implement. The app passes a `SharedHint` built from the glossary at start.
- [ ] **Step 4:** run, expect PASS; app builds.
- [ ] **Step 5: Commit** `feat(engine): speech limits, glossary hint and volumes change while running`.

### Task 5: Outputs can be replaced

**Files:**
- Modify: `crates/engine/src/output.rs`

**Interfaces:**
- Produces: `MixPlayer::replace_outputs(&self, cable: Arc<dyn OutputSide>, headset: Option<Arc<dyn OutputSide>>)`. Old sides go through the same path as a dead side (`kill`, without its warning): queued clips count as finished there, `on_done` fires once all their sides are done, the sound reporter is cleared and `SoundState { playing: None }` is reported if a sound was playing. The sound cache is kept (rates are re-prepared lazily). Throttled-warning timers reset.

- [ ] **Step 1: Failing tests:**

```rust
#[test]
fn replacing_outputs_finishes_what_was_playing() {
    // enqueue a long Game clip on two FakeSides; replace_outputs with two new FakeSides
    // → on_done fires within one events poll, no warning was sent;
    // a clip enqueued afterwards renders on the new sides only.
}

#[test]
fn replacing_outputs_stops_the_sound_and_tells_the_window() { /* SoundState playing None */ }

#[test]
fn replacing_with_no_headset_plays_game_clips_on_the_cable_only() {}
```

- [ ] **Step 2:** run, expect FAIL.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** run, expect PASS.
- [ ] **Step 5: Commit** `feat(engine): mixer outputs can be swapped without losing a phrase`.

### Task 6: Glossary is edited from the window

**Files:**
- Modify: `crates/engine/src/glossary.rs`

**Interfaces:**
- Produces: `#[derive(Serialize, Deserialize)]` on `Glossary` (as `{ "terms": [[pt, en], …] }`); `pub fn Glossary::validate(&self) -> Result<(), EngineError>` (both sides non-empty after trim, Portuguese side unique case-insensitive, at most 100 terms); `pub fn Glossary::save(&self, path: &Path) -> Result<(), EngineError>` writing the `[termos]` table in order (tmp + rename).

- [ ] **Step 1: Failing tests:** `save_round_trips_in_order` (3 terms, one with spaces and accents: `"vai pra base" = "fall back"`), `empty_or_repeated_terms_are_refused` (messages name the term), `missing_file_saves_a_new_one`.
- [ ] **Step 2:** run, expect FAIL.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** run, expect PASS.
- [ ] **Step 5: Commit** `feat(engine): glossary can be validated and saved`.

### Task 7: App — settings, glossary and device swap commands

**Files:**
- Create: `app/src-tauri/src/audio_swap.rs` (opening a new audio set and swapping it in)
- Modify: `app/src-tauri/src/engine_host.rs`, `app/src-tauri/src/main.rs`

**Interfaces:**
- Consumes: Tasks 1–6.
- Produces (commands, all return the new state or a PT-BR error string):
  - `get_settings() -> Settings`, `list_audio_devices() -> { inputs: Vec<String>, outputs: Vec<String> }`.
  - `set_settings(settings: Settings) -> Settings`: validate → `check_keys_free` against the soundboard → refuse device change while T is held → if `audio_differs`: `AudioSwap::prepare(&settings)` (opens mic, CABLE, headset; returns `Err` without touching anything if mic or CABLE fail; a headset failure becomes a warning) then `swap` → apply keys (`SharedKey::set`, `watched_taps`), `FocusRule::set`, `Pipeline::set_config`, `Recorder::set_max_s`, `MixPlayer::set_volumes` → save → emit `engine://settings`.
  - `get_glossary() -> Glossary`, `set_glossary(glossary: Glossary) -> Glossary`: validate → update `SharedHint` → save.
  - Event `engine://focus` with `Foreground` as a string (`"Game" | "App" | "Other" | "None"`), sent by a `focus` thread polling every 100 ms, only on change.
- The recorder and live outputs move behind `Mutex<AudioParts>` in `AppState`; the key thread takes it with `try_lock` on T press. If busy (a swap in progress), the press is ignored with `Notification::Warning { message: "Trocando os dispositivos, aperte de novo." }`.
- The soundboard's `set_sound_key` must also refuse the summon key (it is in `reserved_keys()` from Task 1).

- [ ] **Step 1: Failing test** in `audio_swap.rs` for the pure decision part: `fn plan_swap(old: &Settings, new: &Settings, talk_held: bool) -> Result<bool, String>` → `Err("Solte o T antes de trocar.")` when audio differs and T is held; `Ok(false)` when only volumes differ; `Ok(true)` when the mic differs. Test name `failed_reopen_keeps_the_old_audio` covers `prepare` returning `Err` for a device name that does not exist (`"nao-existe-123"` as mic) — it runs without opening the CABLE because the mic is opened first and fails.
- [ ] **Step 2:** run (`cargo test -p rrt-app`), expect FAIL.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** run, expect PASS; `cargo build -p rrt-app --release` clean.
- [ ] **Step 5: Commit** `feat(app): settings, glossary and devices change from the window`.

### Task 8: Overlay model

**Files:**
- Create: `crates/engine/src/overlay.rs`; Modify: `crates/engine/src/lib.rs`

**Interfaces:**
- Produces:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum OverlayKind { Recording, Live, Working, Sent, Ignored, Profile, Error, Warning }
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OverlayView { pub kind: OverlayKind, pub text: String, pub profile: String }
pub struct OverlayModel { /* current view + until: Option<Instant> */ }
impl OverlayModel {
    pub fn new() -> Self;
    pub fn on_notification(&mut self, n: &Notification, profile: &str, now: Instant);
    pub fn on_profile(&mut self, profile: &str, now: Instant);
    /// What to show now; None = hidden. `may_show` = the focus rule allows it.
    pub fn view(&mut self, now: Instant, may_show: bool) -> Option<OverlayView>;
}
```

  Texts (exact): `"● gravando…"`, `"● ao vivo"`, `"traduzindo…"`, `"→ " + en`, `"ignorado (" + reason + ")"` with the reasons of `main.js` `REASONS` (`fala curta demais`, `nada para enviar`, `ruído`, `sem fala`), profile `emoji + " " + name`, error/warning = the message.
  Timing: Recording/Live/Working have no timer but give up after 25 s; `Ready` ends them (hidden) and starts the 3 s timer of a `Sent`; `Speaking` → Sent; Ignored 3 s; profile 2 s; Error/Warning 8 s and a later `Ready` does not shorten them; `Previewing` changes nothing.

- [ ] **Step 1: Failing tests:** `recording_shows_until_ready`, `sent_phrase_stays_3_s_after_ready`, `ignored_shows_the_reason_for_3_s`, `profile_change_shows_2_s`, `errors_stay_8_s_even_after_ready`, `sticky_states_give_up_after_25_s`, `nothing_shows_when_focus_does_not_allow` (view returns None but the timer keeps running: after focus returns within the 3 s the phrase shows again), `previews_change_nothing`.
- [ ] **Step 2:** run, expect FAIL.
- [ ] **Step 3:** implement.
- [ ] **Step 4:** run, expect PASS.
- [ ] **Step 5: Commit** `feat(engine): overlay model decides what the status window shows`.

### Task 9: Overlay window

**Files:**
- Create: `app/ui/overlay.html`, `app/ui/overlay.js`, `app/ui/overlay.css`, `app/src-tauri/src/overlay.rs`
- Modify: `app/src-tauri/tauri.conf.json` (second window `overlay`: `visible: false`, `decorations: false`, `transparent: true`, `alwaysOnTop: true`, `skipTaskbar: true`, `focus: false`, `resizable: false`, `shadow: false`, 320×48), `app/src-tauri/capabilities/default.json` (windows `main`, `overlay`), `engine_host.rs` (notify also feeds the model; profile changes too).

**Interfaces:**
- Consumes: `OverlayModel` (Task 8), `FocusWatcher`/`FocusRule` (Task 3).
- Produces: thread `overlay` ticking every 100 ms: `view(now, rule.allows(fg) && fg != Foreground::App)`; on change emits `overlay://view` (`OverlayView` or `null`) to the overlay window and shows/hides it. Hidden means `hide()`, not transparent. Position: top-right of the monitor that holds the foreground window (`MonitorFromWindow(GetForegroundWindow())`, `GetMonitorInfoW` work area), 12 px margin, DPI-aware; recomputed on each show.
- The window must never take focus or clicks: `set_ignore_cursor_events(true)` at creation; show it without activating (if `show()` activates on Windows, use `ShowWindow(own_hwnd, SW_SHOWNOACTIVATE)` on our own HWND only).

- [ ] **Step 1:** implement window + thread; overlay UI: one pill, dark translucent background, colored dot per kind (red recording/live/error, amber working/warning, green sent, grey ignored, accent profile), profile label right-aligned when present, 150 ms fade-out.
- [ ] **Step 2: Check without the game (no CABLE audio needed):** open Notepad, focus it, set `only_when_game_focused = false` via the ⚙ (or settings.toml before start), trigger a warning (e.g. `preview_sound` with no headset) → overlay shows top-right; foreground stays Notepad (`GetForegroundWindow` pid unchanged, check with a tiny PowerShell `Add-Type` snippet); a click on the pill reaches Notepad; it hides after 8 s.
- [ ] **Step 3: Commit** `feat(app): status window over the game`.

### Task 10: Main window — ⚙ screen, focus in the top bar

**Files:**
- Modify: `app/ui/index.html`, `app/ui/main.js`, `app/ui/style.css`

**Interfaces:**
- Consumes: Task 7 commands and events, `keyName`/capture mode from stage 3 (reuse for keys).

- [ ] **Step 1:** top bar: state + `· Rob Run em foco` / `· Rob Run fora de foco` (from `engine://focus`; `App` counts as "fora de foco") + `⚙` button. Footer: `segure T no Rob Run · F6 troca o perfil · F7 chama esta janela` with the real keys.
- [ ] **Step 2:** ⚙ screen (replaces home like the drawer, `← voltar`), sections in this order with these labels:
  1. **Dispositivos:** `Microfone` (select), `Saída para o jogo (CABLE)` (select), `Fone` (select + `nenhum`), `Volume no jogo` and `Volume no fone` (0–100 %), `Ouvir minha voz ao vivo no fone` (toggle).
  2. **Teclas:** `Falar`, `Trocar perfil`, `Chamar esta janela` — key badges with the stage 3 capture.
  3. **Jogo:** `Teclas só com o jogo em foco` (toggle), `Executável do jogo` (text).
  4. **Glossário:** rows `como eu falo → como sai em inglês` with ✕, and `＋ adicionar`.
  5. **Avançado:** `Fala mínima (s)` 0.1–2, `Limite de gravação (s)` 5–60, `Sensibilidade a "sem fala"` 0.1–0.95, each with a one-line muted explanation.
  The window's JS also hides it (`hide_main`) on the summon key's `KeyboardEvent.code` (via `keyName`), like Escape, outside key capture and text fields (in a text field, Esc only blurs it).
  Every control saves on `change` (text: on blur/Enter) through `set_settings`/`set_glossary`; a refusal shows in the warn line and the control goes back to the saved value. Device selects show `trocando…` while the swap runs.
- [ ] **Step 3: Harness check** (stub `__TAURI__` as in stage 3, inlined into one page under `.superpowers/ui-harness/`, 380 px): each section renders; a refused key and a refused device change restore the control; Esc and F7 call `hide_main` only outside capture/text fields; glossary add/remove calls `set_glossary`; top bar follows fake `engine://focus`.
- [ ] **Step 4: Commit** `feat(ui): settings screen and focus in the top bar`.

### Task 11: README and owner check in game

**Files:**
- Modify: `README.md`

- [ ] **Step 1:** README: F7, the ⚙ screen (settings.toml is now written by the app; hand comments are lost), the status window (only in borderless window mode).
- [ ] **Step 2:** full suite `-Gpu`, release build.
- [ ] **Step 3: Owner check in game (ask first):** F7/Esc; change the headset and the mic mid-match and talk; change the talk key; the overlay appears/disappears and never takes focus; no perceptible FPS drop.
- [ ] **Step 4: Commit** `docs: stage 4 README`.
