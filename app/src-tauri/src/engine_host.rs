//! Loads the engine in the background, wires the keys to it, and serves the window's commands.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

use rrt_engine::asr::Asr;
use rrt_engine::devices::{default_device_names, list_devices, resolve_all};
use rrt_engine::focus::{FocusRule, FocusWatcher};
use rrt_engine::keys::{Action, Key, KeyEvent, KeyPoller, SharedKey, TalkEvent, TapKeys, action_for};
use rrt_engine::live::{LiveChain, LiveSink};
use rrt_engine::output::{MixPlayer, MixerOutput, OutputSide, Route, SoundState};
use rrt_engine::pipeline::{Input, Notification, Pipeline, PipelineConfig, SharedHint};
use rrt_engine::profiles::{Profile, ProfileStore};
use rrt_engine::recorder::{Recorder, TakeOwner};
use rrt_engine::runtime::prepare_runtime;
use rrt_engine::sounds::{KeyTarget, Sound, SoundBoard, decode_sound};
use rrt_engine::tts::{Tts, VoiceSpec};
use rrt_engine::voices::list_english_voices;
use rrt_engine::{DataDir, EngineError, Glossary, ProfileBook, Settings};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

/// Extra recording after T is released, so the last word is not cut.
const RELEASE_TAIL: Duration = Duration::from_millis(200);
/// What "▶ Ouvir" says.
const PREVIEW_TEXT: &str = "Enemy on the left, let's push together.";
const NOT_READY: &str = "Ainda carregando os modelos…";
const RELEASE_T_FIRST: &str = "Solte o T antes de testar.";

type Notify = Arc<dyn Fn(Notification) + Send + Sync>;

#[derive(Clone, Serialize)]
struct Fatal {
    message: String,
    data_dir: String,
}

/// What exists once the models are loaded.
struct EngineParts {
    pipeline: Arc<Pipeline>,
    recorder: Arc<Recorder>,
    player: Arc<MixPlayer>,
    notify: Notify,
    /// Keys the soundboard must not take (talk, profile), with what they do.
    reserved: Vec<(Key, &'static str)>,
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

/// The single-press keys: profile, summon, stop, and every sound that has a key.
fn watched_taps(profile: Key, summon: Key, board: &SoundBoard) -> Vec<Key> {
    [profile, summon].into_iter().chain(board.tap_keys()).collect()
}

/// The summon key in the game: the main window comes over the game, in front, with focus.
fn summon_main(app: &AppHandle, state: &AppState) {
    let Some(window) = app.get_webview_window("main") else { return };
    state.summoned.store(true, Ordering::SeqCst);
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_always_on_top(true);
    let _ = window.set_focus();
}

/// A summoned window that loses the focus (a click back in the game) stops being on top, so
/// it never covers the game.
pub fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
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

/// A soundboard refusal reads as a sentence of its own in the window.
fn plain(e: EngineError) -> String {
    match e {
        EngineError::Settings(message) => message,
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
    dir: DataDir,
    profiles: ProfileStore,
    /// `profiles.toml` was unreadable: shown as fatal once the UI is listening.
    load_error: Option<String>,
    engine: OnceLock<EngineParts>,
    /// On at every start, never saved: a friend opening the app always gets the translator.
    translation_on: AtomicBool,
    /// T is down (game focused).
    talk_held: AtomicBool,
    /// The current hold of T is live voice (decided at the press).
    live_hold: AtomicBool,
    /// The main window was brought over the game by the summon key (Esc sends it back).
    summoned: AtomicBool,
    sounds: Mutex<Sounds>,
}

impl AppState {
    pub fn new() -> Arc<AppState> {
        let dir = DataDir::resolve();
        let profiles_path = dir.profiles_file();
        let (book, load_error) = match ProfileBook::load(&profiles_path) {
            Ok(book) => (book, None),
            Err(e) => (ProfileBook::defaults(), Some(e.to_string())),
        };
        let profiles = ProfileStore::new(profiles_path, book);
        Arc::new(AppState {
            dir,
            profiles,
            load_error,
            engine: OnceLock::new(),
            translation_on: AtomicBool::new(true),
            talk_held: AtomicBool::new(false),
            live_hold: AtomicBool::new(false),
            summoned: AtomicBool::new(false),
            sounds: Mutex::new(Sounds::default()),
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

static STARTED: Once = Once::new();

/// Called by the UI once its listeners are registered, so no early event is lost.
#[tauri::command]
pub fn ui_ready(app: AppHandle, state: State<'_, Arc<AppState>>) {
    let state = state.inner().clone();
    STARTED.call_once(move || {
        let fatal = |app: &AppHandle, state: &AppState, message: String| {
            let fatal = Fatal { message, data_dir: state.dir.root.display().to_string() };
            let _ = app.emit("engine://fatal", fatal);
        };
        if let Some(message) = state.load_error.clone() {
            fatal(&app, &state, message);
            return;
        }
        let spawned = std::thread::Builder::new().name("engine-start".into()).spawn(move || {
            match start(&app, &state) {
                Ok(parts) => {
                    let _ = state.engine.set(parts);
                }
                Err(e) => fatal(&app, &state, e.to_string()),
            }
        });
        if let Err(e) = spawned {
            eprintln!("engine thread: {e}");
        }
    });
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
    if state.talk_held.load(Ordering::SeqCst) || !engine.recorder.start(TakeOwner::VoiceTest) {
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
    engine.recorder.stop_after(TakeOwner::VoiceTest, RELEASE_TAIL, move |result| match result {
        Ok(_) if discard => notify(Notification::Ready),
        Ok(audio) => pipeline.submit(Input::Speech(audio), Instant::now(), profile, Route::HeadsetOnly),
        Err(e) => notify(Notification::Error { message: e.to_string() }),
    });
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
    let mut sounds = state.sounds();
    let target = index.map_or(KeyTarget::Stop, KeyTarget::Sound);
    sounds.board.set_key(target, &key, &engine.reserved).map_err(plain)?;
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

/// Where live voice goes while translation is off.
struct LiveOutputs {
    cable: LiveSink,
    cable_rate: u32,
    monitor: Option<LiveSink>,
}

impl LiveOutputs {
    fn chain(&self, mic_rate: u32, profile: &Profile) -> LiveChain {
        LiveChain::new(mic_rate, self.cable_rate, profile, self.cable.clone(), self.monitor.clone())
    }
}

fn start(app: &AppHandle, state: &Arc<AppState>) -> Result<EngineParts, EngineError> {
    let dir = &state.dir;
    let settings = Settings::load(&dir.settings_file())?;
    let glossary = Glossary::load(&dir.glossary_file())?;
    prepare_runtime(&dir.runtime_dir())?;
    let (default_in, default_out) = default_device_names();
    let devices = resolve_all(&settings, &list_devices(), default_in.as_deref(), default_out.as_deref())?;

    let mut asr = Asr::load(&dir.whisper_model(), &dir.vad_model())?;
    asr.warm_up()?;
    let mut tts = Tts::load(dir)?;
    tts.warm_up(&VoiceSpec::from(&state.active_profile()))?;

    let notify: Notify = {
        let app = app.clone();
        Arc::new(move |note| {
            let _ = app.emit("engine://notification", note);
        })
    };
    let cable_out = Arc::new(MixerOutput::open(&devices.cable, settings.cable_volume)?);
    let mut headset_problem = None;
    let headset_out = match devices.headset.and_then(|headset| MixerOutput::open(&headset, settings.headset_volume)) {
        Ok(out) => Some(Arc::new(out)),
        Err(_) if !settings.use_headset => None,
        Err(e) => {
            headset_problem = Some(format!("Fone desligado: {e}. A voz continua indo para o jogo."));
            None
        }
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
    let player = Arc::new(MixPlayer::new(
        cable_out.clone(),
        headset_out.clone().map(|h| h as Arc<dyn OutputSide>),
        warn,
        on_sound,
    ));
    let hint: SharedHint = Arc::new(Mutex::new(glossary.hint()));
    let pipeline = Arc::new(Pipeline::new(
        Box::new((asr, hint.clone())),
        Box::new(tts),
        player.clone(),
        PipelineConfig { min_speech_s: settings.min_speech_s, no_speech_threshold: settings.no_speech_threshold },
        notify.clone(),
    ));
    let recorder = Arc::new(Recorder::open(&devices.mic, settings.max_speech_s)?);

    // Live voice on the headset only when asked for, and only at the CABLE's rate (one chain
    // feeds both rings).
    let mut monitor_problem = None;
    let monitor = match (&headset_out, settings.monitor_live_voice) {
        (Some(h), true) if h.rate() == cable_out.rate() => Some(h.live_sink()),
        (Some(_), true) => {
            monitor_problem =
                Some("monitor_live_voice desligado: o fone usa outra taxa de amostragem que o CABLE.".to_string());
            None
        }
        _ => None,
    };
    let live = LiveOutputs { cable: cable_out.live_sink(), cable_rate: cable_out.rate(), monitor };

    let parse = |value: &str| Key::parse(value).ok_or_else(|| EngineError::Settings(format!("tecla inválida: {value}")));
    let talk_key = SharedKey::new(parse(&settings.talk_key)?);
    let profile_key = SharedKey::new(parse(&settings.profile_key)?);
    let summon_key = SharedKey::new(parse(&settings.summon_key)?);
    let reserved = settings.reserved_keys();
    let sound_warnings = state.load_sounds(&player, &reserved);
    let taps = TapKeys::new(watched_taps(profile_key.get(), summon_key.get(), &state.sounds().board));
    let focus_rule = Arc::new(FocusRule::new(settings.only_when_game_focused, &settings.game_process));
    let mut focus = FocusWatcher::new(focus_rule.clone());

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
                            let _ = state.change_profiles(&app, |book| {
                                book.next();
                                Ok(())
                            });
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
        let (recorder, pipeline, notify) = (recorder.clone(), pipeline.clone(), notify.clone());
        let state = state.clone();
        KeyPoller::spawn(
            talk_key.clone(),
            taps.clone(),
            move || { let fg = focus.foreground(); focus.rule().allows(fg) },
            move |event| match event {
                KeyEvent::Talk(TalkEvent::Pressed) => {
                    state.talk_held.store(true, Ordering::SeqCst);
                    if state.translation_on.load(Ordering::SeqCst) {
                        if recorder.start(TakeOwner::TalkKey) {
                            notify(Notification::Recording);
                        }
                    } else {
                        recorder.set_live(Some(live.chain(recorder.rate(), &state.active_profile())));
                        state.live_hold.store(true, Ordering::SeqCst);
                        notify(Notification::Live);
                    }
                }
                // Also sent when the game loses focus while T is held.
                KeyEvent::Talk(TalkEvent::Released(at)) => {
                    state.talk_held.store(false, Ordering::SeqCst);
                    if state.live_hold.swap(false, Ordering::SeqCst) {
                        recorder.release_live();
                        notify(Notification::Ready);
                        return;
                    }
                    let (pipeline, notify) = (pipeline.clone(), notify.clone());
                    let profile = state.active_profile();
                    recorder.stop_after(TakeOwner::TalkKey, RELEASE_TAIL, move |result| match result {
                        Ok(audio) => pipeline.submit(Input::Speech(audio), at, profile, Route::Game),
                        Err(e) => notify(Notification::Error { message: e.to_string() }),
                    });
                }
                KeyEvent::Tap(key) => {
                    let _ = tap_tx.send(key);
                }
            },
        )
    };
    notify(Notification::Ready);
    for message in headset_problem.into_iter().chain(monitor_problem).chain(sound_warnings) {
        notify(Notification::Warning { message });
    }
    Ok(EngineParts { pipeline, recorder, player, notify, reserved, talk_key, profile_key, summon_key, focus_rule, hint, taps, _keys: keys })
}
