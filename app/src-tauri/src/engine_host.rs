//! Loads the engine in the background, wires the keys to it, and serves the window's commands.

use std::sync::{Arc, Once, OnceLock};
use std::time::{Duration, Instant};

use rrt_engine::asr::Asr;
use rrt_engine::devices::{default_device_names, list_devices, resolve_all};
use rrt_engine::focus::FocusWatcher;
use rrt_engine::keys::{Key, KeyEvent, KeyPoller, TalkEvent};
use rrt_engine::output::{MixPlayer, MixerOutput, OutputSide, Route};
use rrt_engine::pipeline::{Input, Notification, Pipeline, PipelineConfig};
use rrt_engine::profiles::{Profile, ProfileStore};
use rrt_engine::recorder::{Recorder, TakeOwner};
use rrt_engine::runtime::prepare_runtime;
use rrt_engine::tts::{Tts, VoiceSpec};
use rrt_engine::voices::list_english_voices;
use rrt_engine::{DataDir, EngineError, Glossary, ProfileBook, Settings};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

/// Extra recording after T is released, so the last word is not cut.
const RELEASE_TAIL: Duration = Duration::from_millis(200);
/// What "▶ Ouvir" says.
const PREVIEW_TEXT: &str = "Enemy on the left, let's push together.";
const NOT_READY: &str = "Ainda carregando os modelos…";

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
    notify: Notify,
    _keys: KeyPoller,
}

/// Shared by the commands and the engine threads.
pub struct AppState {
    dir: DataDir,
    profiles: ProfileStore,
    /// `profiles.toml` was unreadable: shown as fatal once the UI is listening.
    load_error: Option<String>,
    engine: OnceLock<EngineParts>,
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
        Arc::new(AppState { dir, profiles, load_error, engine: OnceLock::new() })
    }

    fn active_profile(&self) -> Profile {
        self.profiles.active_profile()
    }

    fn engine(&self) -> Result<&EngineParts, String> {
        self.engine.get().ok_or_else(|| NOT_READY.to_string())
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
    if !engine.recorder.start(TakeOwner::VoiceTest) {
        return Err("Solte o T antes de testar.".into());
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
        Err(e) => {
            headset_problem = Some(format!("Fone desligado: {e}. A voz continua indo para o jogo."));
            None
        }
    };
    let warn = {
        let notify = notify.clone();
        move |message: String| notify(Notification::Warning { message })
    };
    let player = Arc::new(MixPlayer::new(
        cable_out.clone(),
        headset_out.clone().map(|h| h as Arc<dyn OutputSide>),
        warn,
        |_| {},
    ));
    let pipeline = Arc::new(Pipeline::new(
        Box::new((asr, glossary.hint())),
        Box::new(tts),
        player,
        PipelineConfig { min_speech_s: settings.min_speech_s, no_speech_threshold: settings.no_speech_threshold },
        notify.clone(),
    ));
    let recorder = Arc::new(Recorder::open(&devices.mic, settings.max_speech_s)?);

    let talk_key = Key::parse(&settings.talk_key)
        .ok_or_else(|| EngineError::Settings(format!("tecla inválida: {}", settings.talk_key)))?;
    let profile_key = Key::parse(&settings.profile_key)
        .ok_or_else(|| EngineError::Settings(format!("tecla inválida: {}", settings.profile_key)))?;
    let only_when_focused = settings.only_when_game_focused;
    let mut focus = FocusWatcher::new(&settings.game_process);
    let keys = {
        let (recorder, pipeline, notify) = (recorder.clone(), pipeline.clone(), notify.clone());
        let (app, state) = (app.clone(), state.clone());
        KeyPoller::spawn(
            talk_key,
            vec![profile_key],
            move || !only_when_focused || focus.game_focused(),
            move |event| match event {
                KeyEvent::Talk(TalkEvent::Pressed) => {
                    if recorder.start(TakeOwner::TalkKey) {
                        notify(Notification::Recording);
                    }
                }
                KeyEvent::Talk(TalkEvent::Released(at)) => {
                    let (pipeline, notify) = (pipeline.clone(), notify.clone());
                    let profile = state.active_profile();
                    recorder.stop_after(TakeOwner::TalkKey, RELEASE_TAIL, move |result| match result {
                        Ok(audio) => pipeline.submit(Input::Speech(audio), at, profile, Route::Game),
                        Err(e) => notify(Notification::Error { message: e.to_string() }),
                    });
                }
                KeyEvent::Tap(key) if key == profile_key => {
                    let _ = state.change_profiles(&app, |book| {
                        book.next();
                        Ok(())
                    });
                }
                KeyEvent::Tap(_) => {}
            },
        )
    };
    notify(Notification::Ready);
    if let Some(message) = headset_problem {
        notify(Notification::Warning { message });
    }
    Ok(EngineParts { pipeline, recorder, notify, _keys: keys })
}
