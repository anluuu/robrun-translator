//! Loads the engine in the background and wires the talk key to it; the UI only gets events.

use std::sync::{Arc, Once};
use std::time::Duration;

use rrt_engine::asr::Asr;
use rrt_engine::devices::{default_device_names, list_devices, resolve_all};
use rrt_engine::focus::FocusWatcher;
use rrt_engine::keys::{Key, KeyPoller, TalkEvent};
use rrt_engine::output::{DeviceSink, DualPlayer, Sink};
use rrt_engine::pipeline::{Notification, Pipeline, PipelineConfig};
use rrt_engine::recorder::Recorder;
use rrt_engine::runtime::prepare_runtime;
use rrt_engine::tts::Tts;
use rrt_engine::{DataDir, EngineError, Glossary, Settings};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

/// Extra recording after T is released, so the last word is not cut.
const RELEASE_TAIL: Duration = Duration::from_millis(200);

#[derive(Clone, Serialize)]
struct Fatal {
    message: String,
    data_dir: String,
}

/// Everything that must live as long as the app.
struct Engine {
    _keys: KeyPoller,
    _recorder: Arc<Recorder>,
    _pipeline: Arc<Pipeline>,
}

static STARTED: Once = Once::new();

/// Called by the UI once its listeners are registered, so no early event is lost.
#[tauri::command]
pub fn ui_ready(app: AppHandle) {
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("engine-start".into()).spawn(move || {
            let dir = DataDir::resolve();
            match start(&app, &dir) {
                Ok(engine) => {
                    app.manage(engine);
                }
                Err(e) => {
                    let fatal = Fatal { message: e.to_string(), data_dir: dir.root.display().to_string() };
                    let _ = app.emit("engine://fatal", fatal);
                }
            }
        });
        if let Err(e) = spawned {
            eprintln!("engine thread: {e}");
        }
    });
}

fn start(app: &AppHandle, dir: &DataDir) -> Result<Engine, EngineError> {
    let settings = Settings::load(&dir.settings_file())?;
    let glossary = Glossary::load(&dir.glossary_file())?;
    prepare_runtime(&dir.runtime_dir())?;
    let (default_in, default_out) = default_device_names();
    let devices = resolve_all(&settings, &list_devices(), default_in.as_deref(), default_out.as_deref())?;

    let mut asr = Asr::load(&dir.whisper_model(), &dir.vad_model())?;
    asr.warm_up()?;
    let mut tts = Tts::load(dir, &settings.voice, settings.speed)?;
    tts.warm_up()?;

    let notify: Arc<dyn Fn(Notification) + Send + Sync> = {
        let app = app.clone();
        Arc::new(move |note| {
            let _ = app.emit("engine://notification", note);
        })
    };
    let cable_sink = DeviceSink::open(&devices.cable, settings.cable_volume)?;
    let mut headset_problem = None;
    let headset_sink: Option<Box<dyn Sink>> =
        match devices.headset.and_then(|headset| DeviceSink::open(&headset, settings.headset_volume)) {
            Ok(sink) => Some(Box::new(sink)),
            Err(e) => {
                headset_problem = Some(format!("Fone desligado: {e}. A voz continua indo para o jogo."));
                None
            }
        };
    let warn = {
        let notify = notify.clone();
        move |message: String| notify(Notification::Warning { message })
    };
    let player = Arc::new(DualPlayer::new(Box::new(cable_sink), headset_sink, warn));
    let pipeline = Arc::new(Pipeline::new(
        Box::new((asr, glossary.hint())),
        Box::new(tts),
        player,
        PipelineConfig { min_speech_s: settings.min_speech_s, no_speech_threshold: settings.no_speech_threshold },
        notify.clone(),
    ));
    let recorder = Arc::new(Recorder::open(&devices.mic,settings.max_speech_s)?);

    let key = Key::parse(&settings.talk_key)
        .ok_or_else(|| EngineError::Settings(format!("tecla inválida: {}", settings.talk_key)))?;
    let only_when_focused = settings.only_when_game_focused;
    let mut focus = FocusWatcher::new(&settings.game_process);
    let keys = {
        let (recorder, pipeline, notify) = (recorder.clone(), pipeline.clone(), notify.clone());
        KeyPoller::spawn(
            key,
            move || !only_when_focused || focus.game_focused(),
            move |event| match event {
                TalkEvent::Pressed => {
                    recorder.start();
                    notify(Notification::Recording);
                }
                TalkEvent::Released(at) => {
                    let (pipeline, notify) = (pipeline.clone(), notify.clone());
                    recorder.stop_after(RELEASE_TAIL, move |result| match result {
                        Ok(audio) => pipeline.submit(audio, at),
                        Err(e) => notify(Notification::Error { message: e.to_string() }),
                    });
                }
            },
        )
    };
    notify(Notification::Ready);
    if let Some(message) = headset_problem {
        notify(Notification::Warning { message });
    }
    Ok(Engine { _keys: keys, _recorder: recorder, _pipeline: pipeline })
}
