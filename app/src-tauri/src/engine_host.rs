//! Loads the engine in the background, wires the keys to it, and serves the window's commands.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use rrt_engine::asr::{Asr, whisper_device};
use rrt_engine::devices::{DeviceInfo, list_devices};
use rrt_engine::focus::{FocusRule, FocusWatcher};
use rrt_engine::overlay::OverlayModel;
use rrt_engine::keys::{Action, Key, KeyEvent, KeyPoller, SharedKey, TalkEvent, TapKeys, action_for};
use rrt_engine::output::{MixPlayer, OutputSide, Route, SoundState};
use rrt_engine::pipeline::{Input, Notification, Pipeline, PipelineConfig, SharedHint};
use rrt_engine::profiles::{Profile, ProfileStore};
use rrt_engine::recorder::{Recorder, TakeOwner};
use rrt_engine::gpu::{GPU, Gpu};
use rrt_engine::runtime::prepare_runtime;
use rrt_engine::setup::pc::{best_adapter, query_adapters};
use rrt_engine::setup::manifest::{items, missing};
use rrt_engine::sounds::{KeyTarget, Sound, SoundBoard, decode_sound};
use rrt_engine::tts::{Tts, VoiceSpec, provider_warning};
use rrt_engine::voices::list_english_voices;
use rrt_engine::{DataDir, EngineError, Glossary, ProfileBook, Settings};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::audio_swap::{AudioParts, AudioSet, RELEASE_T_TO_SWAP, plan_swap};
use crate::overlay;
use crate::setup_flow::{Startup, TalkMode, startup, talk_allowed, talk_mode, tap_allowed};
use crate::setup_host::SetupState;

/// Extra recording after T is released, so the last word is not cut.
const RELEASE_TAIL: Duration = Duration::from_millis(200);
/// What "▶ Ouvir" says.
const PREVIEW_TEXT: &str = "Enemy on the left, let's push together.";
const NOT_READY: &str = "Ainda carregando os modelos…";
const RELEASE_T_FIRST: &str = "Solte o T antes de testar.";
const SWAPPING_DEVICES: &str = "Trocando os dispositivos, aperte de novo.";

type Notify = Arc<dyn Fn(Notification) + Send + Sync>;

#[derive(Clone, Serialize)]
struct Fatal {
    message: String,
    data_dir: String,
}

/// `setup://needed`: the first-run screens (or the repair screen) come before the engine.
#[derive(Clone, Serialize)]
struct Needed {
    first_run: bool,
}

/// What exists once the models are loaded.
struct EngineParts {
    pipeline: Arc<Pipeline>,
    /// Mic and live outputs; swapped as a whole when the devices change (T takes it with
    /// `try_lock`, so a press during a swap is refused instead of waiting).
    audio: Arc<Mutex<AudioParts>>,
    player: Arc<MixPlayer>,
    notify: Notify,
    /// What `settings.toml` says now; held for the whole of a change, so changes never mix.
    settings: Mutex<Settings>,
    talk_key: SharedKey,
    profile_key: SharedKey,
    summon_key: SharedKey,
    focus_rule: Arc<FocusRule>,
    /// The glossary hint Whisper reads per phrase; the glossary editor replaces it.
    hint: SharedHint,
    /// What the key thread watches besides T; follows the soundboard.
    taps: TapKeys,
    _keys: KeyPoller,
}

impl EngineParts {
    fn recorder(&self) -> Arc<Recorder> {
        lock(&self.audio).recorder.clone()
    }

    /// Keys the soundboard must not take (talk, profile, summon), with what they do.
    fn reserved(&self) -> Vec<(Key, &'static str)> {
        lock(&self.settings).reserved_keys()
    }
}

/// "🎩 Michael", as the status window shows the profile.
fn profile_label(profile: &Profile) -> String {
    format!("{} {}", profile.emoji, profile.name)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The single-press keys: profile, summon, stop, and every sound that has a key.
fn watched_taps(profile: Key, summon: Key, board: &SoundBoard) -> Vec<Key> {
    [profile, summon].into_iter().chain(board.tap_keys()).collect()
}

/// The summon key in the game: the main window comes over the game, in front, with focus.
fn summon_main(app: &AppHandle, state: &AppState) {
    let Some(window) = app.get_webview_window("main") else { return };
    // Pressed in the window itself (keys not limited to the game): the window's own key
    // handler sends it back; summoning here too would undo that.
    if window.is_focused().unwrap_or(false) {
        return;
    }
    state.summoned.store(true, Ordering::SeqCst);
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_always_on_top(true);
    let _ = window.set_focus();
}

/// A summoned window that loses the focus (a click back in the game) stops being on top, so
/// it never covers the game.
pub fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    // Closing the window stops a download (the .part stays, so the next start resumes it) and
    // ends the program: the hidden overlay would otherwise keep it alive, still reading T.
    if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
        window.state::<SetupState>().cancel();
        window.app_handle().exit(0);
    }
    if window.label() == "main"
        && matches!(event, tauri::WindowEvent::Focused(false))
        && window.state::<Arc<AppState>>().summoned.swap(false, Ordering::SeqCst)
    {
        let _ = window.set_always_on_top(false);
    }
}

/// Esc or the summon key in a summoned window: minimized, so Windows gives the focus back to
/// the window before it (normally the game). Nothing is called on the game's window. Does
/// nothing (false) when the window was opened normally, so Esc never hides it by surprise.
#[tauri::command]
pub fn hide_main(app: AppHandle, state: State<'_, Arc<AppState>>) -> bool {
    if !state.summoned.swap(false, Ordering::SeqCst) {
        return false;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_always_on_top(false);
        let _ = window.minimize();
    }
    true
}

/// A settings, glossary or soundboard refusal reads as a sentence of its own in the window.
fn plain(e: EngineError) -> String {
    match e {
        EngineError::Settings(message) | EngineError::Glossary(message) => message,
        e => e.to_string(),
    }
}

/// The soundboard list and its decoded audio, by file name.
#[derive(Default)]
struct Sounds {
    board: SoundBoard,
    decoded: HashMap<String, Sound>,
}

/// Shared by the commands and the engine threads.
pub struct AppState {
    pub(crate) dir: DataDir,
    profiles: ProfileStore,
    /// `profiles.toml` was unreadable: shown as fatal once the UI is listening.
    load_error: Option<String>,
    engine: OnceLock<EngineParts>,
    /// The engine start was spawned (at most once per run).
    engine_spawned: AtomicBool,
    /// The final test of the first run: T works with this window focused and plays only on
    /// the headset; soundboard keys are ignored.
    pub(crate) test_armed: AtomicBool,
    /// The current hold of T is a final-test phrase (decided at the press).
    test_hold: AtomicBool,
    /// On at every start, never saved: a friend opening the app always gets the translator.
    translation_on: AtomicBool,
    /// T is down (game focused).
    talk_held: AtomicBool,
    /// The current hold of T is live voice (decided at the press).
    live_hold: AtomicBool,
    /// The main window was brought over the game by the summon key (Esc sends it back).
    summoned: AtomicBool,
    sounds: Mutex<Sounds>,
    /// What the status window over the game shows; fed by every notification.
    overlay: Arc<Mutex<OverlayModel>>,
}

impl AppState {
    pub fn new() -> Arc<AppState> {
        AppState::with_dir(DataDir::resolve())
    }

    fn with_dir(dir: DataDir) -> Arc<AppState> {
        let profiles_path = dir.profiles_file();
        let (book, load_error) = match ProfileBook::load(&profiles_path) {
            Ok(book) => (book, None),
            Err(e) => (ProfileBook::defaults(), Some(e.to_string())),
        };
        let profiles = ProfileStore::new(profiles_path, book);
        // The window lists the sounds before the engine starts; decoding (and setting aside an
        // invalid file, with a warning) waits for `load_sounds`.
        let board = SoundBoard::load(&dir.sounds_file()).unwrap_or_default();
        Arc::new(AppState {
            dir,
            profiles,
            load_error,
            engine: OnceLock::new(),
            engine_spawned: AtomicBool::new(false),
            test_armed: AtomicBool::new(false),
            test_hold: AtomicBool::new(false),
            translation_on: AtomicBool::new(true),
            talk_held: AtomicBool::new(false),
            live_hold: AtomicBool::new(false),
            summoned: AtomicBool::new(false),
            sounds: Mutex::new(Sounds { board, decoded: HashMap::new() }),
            overlay: Arc::new(Mutex::new(OverlayModel::new())),
        })
    }

    fn active_profile(&self) -> Profile {
        self.profiles.active_profile()
    }

    fn engine(&self) -> Result<&EngineParts, String> {
        self.engine.get().ok_or_else(|| NOT_READY.to_string())
    }

    fn sounds(&self) -> MutexGuard<'_, Sounds> {
        self.sounds.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Applies `change`, saves, and tells the window. A failed save keeps the change in memory
    /// and shows a warning; a refused change (bad values) changes nothing.
    fn change_profiles(
        &self,
        app: &AppHandle,
        change: impl FnOnce(&mut ProfileBook) -> Result<(), EngineError>,
    ) -> Result<ProfileBook, String> {
        self.profiles
            .change(change, |book, save_error| {
                if let Some(e) = save_error {
                    let message = format!("não consegui salvar os perfis: {e}");
                    let _ = app.emit("engine://notification", Notification::Warning { message });
                }
                let _ = app.emit("engine://profiles", book);
            })
            .map_err(|e| e.to_string())
    }

    /// Reads `sounds.toml` and decodes every sound. Returns warnings for the window. An invalid
    /// file is set aside as `sounds.toml.bad` (so a later save cannot destroy it) and the
    /// soundboard starts empty. Keys the settings now use for talk/profile are taken away.
    fn load_sounds(&self, player: &MixPlayer, reserved: &[(Key, &str)]) -> Vec<String> {
        let mut warnings = Vec::new();
        let path = self.dir.sounds_file();
        let mut board = match SoundBoard::load(&path) {
            Ok(board) => board,
            Err(e) => {
                let bad = path.with_extension("toml.bad");
                let _ = std::fs::rename(&path, &bad);
                warnings.push(format!("{e}. O soundboard começou vazio; o arquivo antigo ficou em {}.", bad.display()));
                SoundBoard::default()
            }
        };
        let freed = board.free_reserved(reserved);
        if !freed.is_empty()
            && let Err(e) = board.save(&path)
        {
            warnings.push(format!("não consegui salvar o soundboard: {e}"));
        }
        warnings.extend(freed);
        let mut decoded = HashMap::new();
        for (i, entry) in board.sounds.iter().enumerate() {
            match decode_sound(&board.path_of(&self.dir, i)) {
                Ok((sound, _)) => {
                    player.prepare_sound(&sound.samples, sound.rate);
                    decoded.insert(entry.file.clone(), sound);
                }
                Err(e) => warnings.push(format!("O som \"{}\" não vai tocar: {e}", entry.name)),
            }
        }
        *self.sounds() = Sounds { board, decoded };
        warnings
    }

    fn play_sound(&self, player: &MixPlayer, index: usize, route: Route) -> Result<(), String> {
        let sounds = self.sounds();
        let entry = sounds.board.sounds.get(index).ok_or("esse som não existe mais")?;
        let sound = sounds.decoded.get(&entry.file).ok_or_else(|| format!("O som \"{}\" não pôde ser lido.", entry.name))?;
        player.play_sound(&entry.name, sound.samples.clone(), sound.rate, route);
        Ok(())
    }

    /// Saves the board (a failure is a warning; the change stays in memory), points the key
    /// thread at its keys, and tells the window.
    fn sounds_changed(&self, app: &AppHandle, sounds: &Sounds) -> SoundBoard {
        if let Err(e) = sounds.board.save(&self.dir.sounds_file()) {
            let message = format!("não consegui salvar o soundboard: {e}");
            let _ = app.emit("engine://notification", Notification::Warning { message });
        }
        if let Some(engine) = self.engine.get() {
            engine.taps.set(watched_taps(engine.profile_key.get(), engine.summon_key.get(), &sounds.board));
        }
        let board = sounds.board.clone();
        let _ = app.emit("engine://sounds", &board);
        board
    }
}

fn fatal(app: &AppHandle, state: &AppState, message: String) {
    let fatal = Fatal { message, data_dir: state.dir.root.display().to_string() };
    let _ = app.emit("engine://fatal", fatal);
}

/// Called by the UI once its listeners are registered, so no early event is lost. Loads the
/// engine, or first asks for the first-run screens (never finished) or the repair screen
/// (finished, but a downloaded file is gone).
#[tauri::command]
pub fn ui_ready(app: AppHandle, state: State<'_, Arc<AppState>>) {
    let state = state.inner().clone();
    if let Some(message) = state.load_error.clone() {
        fatal(&app, &state, message);
        return;
    }
    if state.engine_spawned.load(Ordering::SeqCst) {
        return;
    }
    let settings = match Settings::load(&state.dir.settings_file()) {
        Ok(settings) => settings,
        Err(e) => return fatal(&app, &state, e.to_string()),
    };
    match startup(settings.setup_done, missing(&state.dir.root, &items()).len()) {
        Startup::Engine => spawn_engine(&app, &state),
        mode => {
            let _ = app.emit("setup://needed", Needed { first_run: mode == Startup::FirstRun });
        }
    }
}

/// Loads the models and wires the keys, on a thread of its own; at most once per run.
pub(crate) fn spawn_engine(app: &AppHandle, state: &Arc<AppState>) {
    if state.engine_spawned.swap(true, Ordering::SeqCst) {
        return;
    }
    let (app, state) = (app.clone(), state.clone());
    let spawned = std::thread::Builder::new().name("engine-start".into()).spawn(move || match start(&app, &state) {
        Ok(parts) => {
            let _ = state.engine.set(parts);
        }
        Err(e) => fatal(&app, &state, e.to_string()),
    });
    if let Err(e) = spawned {
        eprintln!("engine thread: {e}");
    }
}

#[tauri::command]
pub fn get_profiles(state: State<'_, Arc<AppState>>) -> ProfileBook {
    state.profiles.snapshot()
}

#[tauri::command]
pub fn list_voices(state: State<'_, Arc<AppState>>) -> Result<Vec<String>, String> {
    list_english_voices(&state.dir.kokoro_voices()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn select_profile(app: AppHandle, state: State<'_, Arc<AppState>>, index: usize) -> Result<ProfileBook, String> {
    state.change_profiles(&app, |book| book.select(index))
}

#[tauri::command]
pub fn save_profile(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    index: Option<usize>,
    profile: Profile,
) -> Result<ProfileBook, String> {
    state.change_profiles(&app, |book| book.upsert(index, profile).map(|_| ()))
}

#[tauri::command]
pub fn delete_profile(app: AppHandle, state: State<'_, Arc<AppState>>, index: usize) -> Result<ProfileBook, String> {
    state.change_profiles(&app, |book| book.remove(index))
}

/// "▶ Ouvir": a sample sentence with the draft profile, on the headset only.
#[tauri::command]
pub fn preview_voice(state: State<'_, Arc<AppState>>, profile: Profile) -> Result<(), String> {
    profile.validate().map_err(|e| e.to_string())?;
    let engine = state.engine()?;
    engine.pipeline.submit(Input::Text(PREVIEW_TEXT.into()), Instant::now(), profile, Route::HeadsetOnly);
    Ok(())
}

/// "🎤 Testar com minha voz", button pressed: checks the draft, then starts a test take.
/// Refused while T is held, so a test never mixes with speech for the game.
#[tauri::command]
pub fn test_voice_start(state: State<'_, Arc<AppState>>, profile: Profile) -> Result<(), String> {
    profile.validate().map_err(|e| e.to_string())?;
    let engine = state.engine()?;
    if state.talk_held.load(Ordering::SeqCst) || !engine.recorder().start(TakeOwner::VoiceTest) {
        return Err(RELEASE_T_FIRST.into());
    }
    (engine.notify)(Notification::Recording);
    Ok(())
}

/// Button released: translate and play with the draft profile, on the headset only. The take
/// always ends here; a draft that became invalid meanwhile throws the audio away.
#[tauri::command]
pub fn test_voice_stop(state: State<'_, Arc<AppState>>, profile: Profile) -> Result<(), String> {
    let engine = state.engine()?;
    let (pipeline, notify) = (engine.pipeline.clone(), engine.notify.clone());
    let invalid = profile.validate().err().map(|e| e.to_string());
    let discard = invalid.is_some();
    let stopping = {
        let notify = notify.clone();
        engine.recorder().stop_after(TakeOwner::VoiceTest, RELEASE_TAIL, move |result| match result {
            Ok(_) if discard => notify(Notification::Ready),
            Ok(audio) => pipeline.submit(Input::Speech(audio), Instant::now(), profile, Route::HeadsetOnly),
            Err(e) => notify(Notification::Error { message: e.to_string() }),
        })
    };
    // The take was on a mic that a device change closed: the window must still leave "gravando"
    // (unless T is recording, which owns that state).
    if !stopping && !state.talk_held.load(Ordering::SeqCst) {
        notify(Notification::Ready);
    }
    invalid.map_or(Ok(()), Err)
}

#[tauri::command]
pub fn get_translation(state: State<'_, Arc<AppState>>) -> bool {
    state.translation_on.load(Ordering::SeqCst)
}

/// The toggle card. Refused while T is held, so one hold is never half translated, half live.
#[tauri::command]
pub fn set_translation(state: State<'_, Arc<AppState>>, on: bool) -> Result<bool, String> {
    if state.talk_held.load(Ordering::SeqCst) {
        return Err("Solte o T antes de trocar.".into());
    }
    state.translation_on.store(on, Ordering::SeqCst);
    Ok(on)
}

#[tauri::command]
pub fn get_sounds(state: State<'_, Arc<AppState>>) -> SoundBoard {
    state.sounds().board.clone()
}

/// A file dropped on the window. Decoding and resampling can take a moment, so this runs off
/// the UI thread and without holding the soundboard lock (sound keys keep working meanwhile).
/// The new sound has no key: the window asks for one.
#[tauri::command]
pub async fn add_sound(app: AppHandle, state: State<'_, Arc<AppState>>, path: String) -> Result<SoundBoard, String> {
    let engine = state.engine()?;
    let source = PathBuf::from(&path);
    let (sound, warning) = decode_sound(&source).map_err(|e| e.to_string())?;
    engine.player.prepare_sound(&sound.samples, sound.rate);
    let mut sounds = state.sounds();
    let index = sounds.board.add_decoded(&state.dir, &source, &sound).map_err(|e| e.to_string())?;
    let file = sounds.board.sounds[index].file.clone();
    sounds.decoded.insert(file, sound);
    if let Some(message) = warning {
        let _ = app.emit("engine://notification", Notification::Warning { message });
    }
    Ok(state.sounds_changed(&app, &sounds))
}

/// The key picked in the window for a sound (`index`) or for stopping (`index` null); an empty
/// `key` clears it. Refused (with the reason) when the key does something else already.
#[tauri::command]
pub fn set_sound_key(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    index: Option<usize>,
    key: String,
) -> Result<SoundBoard, String> {
    let engine = state.engine()?;
    // Read before the soundboard lock: the settings lock is always taken first.
    let reserved = engine.reserved();
    let mut sounds = state.sounds();
    let target = index.map_or(KeyTarget::Stop, KeyTarget::Sound);
    sounds.board.set_key(target, &key, &reserved).map_err(plain)?;
    Ok(state.sounds_changed(&app, &sounds))
}

#[tauri::command]
pub fn remove_sound(app: AppHandle, state: State<'_, Arc<AppState>>, index: usize) -> Result<SoundBoard, String> {
    let mut sounds = state.sounds();
    let file = sounds.board.sounds.get(index).map(|s| s.file.clone()).ok_or("esse som não existe mais")?;
    sounds.board.remove(&state.dir, index).map_err(|e| e.to_string())?;
    sounds.decoded.remove(&file);
    Ok(state.sounds_changed(&app, &sounds))
}

/// A click on a sound: the headset only.
#[tauri::command]
pub fn preview_sound(state: State<'_, Arc<AppState>>, index: usize) -> Result<(), String> {
    let engine = state.engine()?;
    state.play_sound(&engine.player, index, Route::HeadsetOnly)
}

#[tauri::command]
pub fn stop_sound(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.engine()?.player.stop_sound();
    Ok(())
}

#[tauri::command]
pub fn get_settings(state: State<'_, Arc<AppState>>) -> Result<Settings, String> {
    current_settings(&state)
}

/// What the engine runs with, or `settings.toml` before the engine is loaded (first run).
pub(crate) fn current_settings(state: &AppState) -> Result<Settings, String> {
    match state.engine.get() {
        Some(engine) => Ok(lock(&engine.settings).clone()),
        None => Settings::load(&state.dir.settings_file()).map_err(plain),
    }
}

#[derive(Serialize)]
pub struct AudioDevices {
    inputs: Vec<String>,
    outputs: Vec<String>,
}

/// Windows' names, for the device lists of the ⚙ screen.
#[tauri::command]
pub async fn list_audio_devices() -> AudioDevices {
    let all = list_devices();
    let names = |keep: fn(&DeviceInfo) -> bool| all.iter().filter(|d| keep(d)).map(|d| d.name.clone()).collect();
    AudioDevices { inputs: names(|d| d.input), outputs: names(|d| d.output) }
}

/// A change from the ⚙ screen. Everything that can fail (values, keys, opening new devices,
/// saving) happens before anything changes, so a refusal leaves the app as it was. Runs off the
/// UI thread: opening devices takes a moment.
#[tauri::command]
pub async fn set_settings(app: AppHandle, state: State<'_, Arc<AppState>>, settings: Settings) -> Result<Settings, String> {
    apply_settings(&app, &state, settings)
}

/// `set_settings`, also used by the first run. Before the engine is spawned there is nothing to
/// apply: checked and saved only. While it loads, refused (it read the file already).
pub(crate) fn apply_settings(app: &AppHandle, state: &AppState, settings: Settings) -> Result<Settings, String> {
    let Some(engine) = state.engine.get() else {
        if state.engine_spawned.load(Ordering::SeqCst) {
            return Err(NOT_READY.into());
        }
        settings.validate().map_err(plain)?;
        let board = SoundBoard::load(&state.dir.sounds_file()).unwrap_or_default();
        settings.check_keys_free(&board).map_err(plain)?;
        settings.save(&state.dir.settings_file()).map_err(plain)?;
        let _ = app.emit("engine://settings", &settings);
        return Ok(settings);
    };
    let mut current = lock(&engine.settings);
    settings.validate().map_err(plain)?;
    settings.check_keys_free(&state.sounds().board).map_err(plain)?;
    let mut audio = None;
    if plan_swap(&current, &settings, state.talk_held.load(Ordering::SeqCst))? {
        let parts = lock(&engine.audio);
        // Checked again under the lock: a press that got in first holds T now.
        if state.talk_held.load(Ordering::SeqCst) {
            return Err(RELEASE_T_TO_SWAP.into());
        }
        let set = AudioSet::open(&settings)
            .map_err(|e| format!("Não consegui abrir os dispositivos novos ({e}). Continuo com os anteriores."))?;
        audio = Some((parts, set));
    }
    settings.save(&state.dir.settings_file()).map_err(plain)?;

    if let Some((mut parts, set)) = audio {
        for message in set.swap_into(&engine.player, &mut parts) {
            (engine.notify)(Notification::Warning { message });
        }
    }
    let parse = |value: &str| Key::parse(value).expect("validated");
    engine.talk_key.set(parse(&settings.talk_key));
    engine.profile_key.set(parse(&settings.profile_key));
    engine.summon_key.set(parse(&settings.summon_key));
    engine.taps.set(watched_taps(engine.profile_key.get(), engine.summon_key.get(), &state.sounds().board));
    engine.focus_rule.set(settings.only_when_game_focused, &settings.game_process);
    engine.pipeline.set_config(PipelineConfig {
        min_speech_s: settings.min_speech_s,
        no_speech_threshold: settings.no_speech_threshold,
    });
    engine.recorder().set_max_s(settings.max_speech_s);
    engine.player.set_volumes(settings.cable_volume, settings.headset_volume);
    *current = settings.clone();
    let _ = app.emit("engine://settings", &settings);
    Ok(settings)
}

#[tauri::command]
pub fn get_glossary(state: State<'_, Arc<AppState>>) -> Result<Glossary, String> {
    Glossary::load(&state.dir.glossary_file()).map_err(plain)
}

/// Saved first; Whisper gets the new hint from the next phrase.
#[tauri::command]
pub fn set_glossary(state: State<'_, Arc<AppState>>, glossary: Glossary) -> Result<Glossary, String> {
    glossary.save(&state.dir.glossary_file()).map_err(plain)?;
    if let Some(engine) = state.engine.get() {
        *lock(&engine.hint) = glossary.hint();
    }
    Ok(glossary)
}

fn start(app: &AppHandle, state: &Arc<AppState>) -> Result<EngineParts, EngineError> {
    let dir = &state.dir;
    let settings = Settings::load(&dir.settings_file())?;
    let glossary = Glossary::load(&dir.glossary_file())?;
    prepare_runtime(&dir.runtime_dir())?;
    // Devices first: a missing mic or CABLE is reported before the models take their time.
    let audio_set = AudioSet::open(&settings)?;

    // AMD build: Whisper (Vulkan) and Kokoro (DirectML) run on the card with the most memory,
    // the one the PC check names. The NVIDIA build keeps CUDA's own pick.
    let card = match GPU {
        Gpu::Amd => best_adapter(&query_adapters()).cloned(),
        Gpu::Nvidia => None,
    };
    let device = whisper_device(card.as_ref().map(|c| c.name.as_str()))?;
    let mut asr = Asr::load_on(&dir.whisper_model(), &dir.vad_model(), device)?;
    asr.warm_up()?;
    let tts = Tts::load_warm(dir, card.as_ref().map(|c| c.index), &VoiceSpec::from(&state.active_profile()))?;
    let voice_warning = provider_warning(tts.provider()).map(str::to_string);

    let notify: Notify = {
        let (app, state) = (app.clone(), state.clone());
        Arc::new(move |note| {
            let label = profile_label(&state.active_profile());
            lock(&state.overlay).on_notification(&note, &label, Instant::now());
            let _ = app.emit("engine://notification", note);
        })
    };
    let warn = {
        let notify = notify.clone();
        move |message: String| notify(Notification::Warning { message })
    };
    let on_sound = {
        let app = app.clone();
        move |sound: SoundState| {
            let _ = app.emit("engine://sound", sound);
        }
    };
    let AudioSet { parts, cable, headset, warnings: audio_warnings } = audio_set;
    let player = Arc::new(MixPlayer::new(cable, headset.map(|h| h as Arc<dyn OutputSide>), warn, on_sound));
    let audio = Arc::new(Mutex::new(parts));
    let hint: SharedHint = Arc::new(Mutex::new(glossary.hint()));
    let pipeline = Arc::new(Pipeline::new(
        Box::new((asr, hint.clone())),
        Box::new(tts),
        player.clone(),
        PipelineConfig { min_speech_s: settings.min_speech_s, no_speech_threshold: settings.no_speech_threshold },
        notify.clone(),
    ));
    let parse = |value: &str| Key::parse(value).ok_or_else(|| EngineError::Settings(format!("tecla inválida: {value}")));
    let talk_key = SharedKey::new(parse(&settings.talk_key)?);
    let profile_key = SharedKey::new(parse(&settings.profile_key)?);
    let summon_key = SharedKey::new(parse(&settings.summon_key)?);
    let sound_warnings = state.load_sounds(&player, &settings.reserved_keys());
    // Loading may have taken keys away (or set an invalid file aside): the window shows that.
    let _ = app.emit("engine://sounds", &state.sounds().board);
    let taps = TapKeys::new(watched_taps(profile_key.get(), summon_key.get(), &state.sounds().board));
    let focus_rule = Arc::new(FocusRule::new(settings.only_when_game_focused, &settings.game_process));
    let mut focus = FocusWatcher::new(focus_rule.clone());
    overlay::spawn_status_thread(app, focus_rule.clone(), state.overlay.clone())?;

    // Taps (profile, sounds, stop) run on their own thread: they take the soundboard and
    // profile locks, and the key thread must never wait, or a T release (ending live voice on
    // the CABLE) would wait with it.
    let (tap_tx, tap_rx) = std::sync::mpsc::channel::<Key>();
    {
        let (notify, player, app, state) = (notify.clone(), player.clone(), app.clone(), state.clone());
        let (profile_key, summon_key) = (profile_key.clone(), summon_key.clone());
        std::thread::Builder::new()
            .name("key-taps".into())
            .spawn(move || {
                for key in tap_rx {
                    if key == summon_key.get() {
                        summon_main(&app, &state);
                        continue;
                    }
                    let action = action_for(key, profile_key.get(), &state.sounds().board);
                    match action {
                        Some(Action::Profile) => {
                            let changed = state.change_profiles(&app, |book| {
                                book.next();
                                Ok(())
                            });
                            if let Ok(book) = changed {
                                let label = profile_label(book.active_profile());
                                lock(&state.overlay).on_profile(&label, Instant::now());
                            }
                        }
                        Some(Action::StopSound) => player.stop_sound(),
                        Some(Action::Sound(index)) => {
                            if let Err(message) = state.play_sound(&player, index, Route::Game) {
                                notify(Notification::Warning { message });
                            }
                        }
                        None => {}
                    }
                }
            })
            .map_err(|e| EngineError::Device(format!("thread das teclas: {e}")))?;
    }

    let keys = {
        let (audio, pipeline, notify) = (audio.clone(), pipeline.clone(), notify.clone());
        let state = state.clone();
        KeyPoller::spawn(
            talk_key.clone(),
            taps.clone(),
            {
                let state = state.clone();
                move || {
                    let fg = focus.foreground();
                    talk_allowed(focus.rule().allows(fg), fg, state.test_armed.load(Ordering::SeqCst))
                }
            },
            move |event| match event {
                KeyEvent::Talk(TalkEvent::Pressed) => {
                    // Never wait for a device swap: the press is refused and said so.
                    let Ok(parts) = audio.try_lock() else {
                        notify(Notification::Warning { message: SWAPPING_DEVICES.into() });
                        return;
                    };
                    // Set under the audio lock, so a swap that comes after sees T held.
                    state.talk_held.store(true, Ordering::SeqCst);
                    let recorder = &parts.recorder;
                    let armed = state.test_armed.load(Ordering::SeqCst);
                    match talk_mode(armed, state.translation_on.load(Ordering::SeqCst)) {
                        TalkMode::Translate(route) => {
                            state.test_hold.store(route == Route::HeadsetOnly, Ordering::SeqCst);
                            if recorder.start(TakeOwner::TalkKey) {
                                notify(Notification::Recording);
                            }
                        }
                        TalkMode::Live => {
                            recorder.set_live(Some(parts.live.chain(recorder.rate(), &state.active_profile())));
                            state.live_hold.store(true, Ordering::SeqCst);
                            notify(Notification::Live);
                        }
                    }
                }
                // Also sent when the game loses focus while T is held.
                KeyEvent::Talk(TalkEvent::Released(at)) => {
                    // A refused press has nothing to end. An accepted one keeps any swap out
                    // (T held), so this lock is only ever held for an instant.
                    if !state.talk_held.swap(false, Ordering::SeqCst) {
                        return;
                    }
                    let recorder = lock(&audio).recorder.clone();
                    if state.live_hold.swap(false, Ordering::SeqCst) {
                        recorder.release_live();
                        notify(Notification::Ready);
                        return;
                    }
                    let route = if state.test_hold.swap(false, Ordering::SeqCst) { Route::HeadsetOnly } else { Route::Game };
                    let (pipeline, notify) = (pipeline.clone(), notify.clone());
                    let profile = state.active_profile();
                    recorder.stop_after(TakeOwner::TalkKey, RELEASE_TAIL, move |result| match result {
                        Ok(audio) => pipeline.submit(Input::Speech(audio), at, profile, route),
                        Err(e) => notify(Notification::Error { message: e.to_string() }),
                    });
                }
                KeyEvent::Tap(key) => {
                    // During the final test a sound would reach the game: ignored.
                    if tap_allowed(state.test_armed.load(Ordering::SeqCst)) {
                        let _ = tap_tx.send(key);
                    }
                }
            },
        )
    };
    notify(Notification::Ready);
    for message in audio_warnings.into_iter().chain(sound_warnings).chain(voice_warning) {
        notify(Notification::Warning { message });
    }
    Ok(EngineParts {
        pipeline,
        audio,
        player,
        notify,
        settings: Mutex::new(settings),
        talk_key,
        profile_key,
        summon_key,
        focus_rule,
        hint,
        taps,
        _keys: keys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window asks for the soundboard before the engine loads (it starts on `ui_ready`),
    /// so the saved list must be there from the start, not only after the models load.
    #[test]
    fn saved_sounds_are_known_before_the_engine_starts() {
        let data = tempfile::tempdir().unwrap();
        let dir = DataDir { root: data.path().to_path_buf() };
        let entry = rrt_engine::sounds::SoundEntry {
            name: "Buzina".into(),
            emoji: "🔊".into(),
            file: "buzina.wav".into(),
            key: "1".into(),
        };
        SoundBoard { stop_key: "Num0".into(), sounds: vec![entry] }.save(&dir.sounds_file()).unwrap();

        let state = AppState::with_dir(dir);

        let names: Vec<String> = state.sounds().board.sounds.iter().map(|s| s.name.clone()).collect();
        assert_eq!(names, ["Buzina"]);
    }
}
