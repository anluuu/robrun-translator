//! The first-run commands: PC check, downloads, devices, mic meter, headset beep, final test.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rrt_engine::devices::{default_device_names, list_devices, resolve_device};
use rrt_engine::output::test_beep;
use rrt_engine::recorder::Recorder;
use rrt_engine::setup::download::{Downloader, Phase, Progress};
use rrt_engine::setup::links::{self, LinkTarget};
use rrt_engine::setup::manifest::{items, missing, required_free};
use rrt_engine::gpu::{GPU, Gpu};
use rrt_engine::setup::pc::{PcReport, check_pc, free_space, query_adapters, query_nvidia, vulkan_ready};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::engine_host::{AppState, apply_settings, current_settings, spawn_engine};
use crate::setup_flow::is_cable;

const BEEP_ON_CABLE: &str = "O fone não pode ser o CABLE.";
const RETRY: Duration = Duration::from_secs(5);
const STALL: Duration = Duration::from_secs(30);
const LEVEL_EVERY: Duration = Duration::from_millis(50);

/// Download and meter threads of the first run.
#[derive(Default)]
pub struct SetupState {
    /// Set when the window closes: the download stops (its `.part` stays for next time).
    cancel: Arc<AtomicBool>,
    /// A download thread is running.
    downloading: Arc<AtomicBool>,
    /// Stops the running mic meter.
    meter: Mutex<Option<Arc<AtomicBool>>>,
}

impl SetupState {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        self.stop_meter();
    }

    fn stop_meter(&self) {
        if let Some(stop) = self.meter.lock().unwrap_or_else(|e| e.into_inner()).take() {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// Downloads what is missing, on its own thread; does nothing while one runs.
    fn start_download(&self, app: &AppHandle, root: PathBuf) {
        if self.downloading.swap(true, Ordering::SeqCst) {
            return;
        }
        self.cancel.store(false, Ordering::SeqCst);
        let (app, cancel, downloading) = (app.clone(), self.cancel.clone(), self.downloading.clone());
        let spawned = std::thread::Builder::new().name("setup-download".into()).spawn(move || {
            let todo = missing(&root, &items());
            let downloader = Downloader { root, retry: RETRY, stall: STALL, free_space: Box::new(free_space) };
            let _ = downloader.run(&todo, &cancel, &mut |p| {
                let _ = app.emit("setup://progress", p);
            });
            downloading.store(false, Ordering::SeqCst);
        });
        if spawned.is_err() {
            self.downloading.store(false, Ordering::SeqCst);
        }
    }
}

/// "Seu PC aguenta?". When nothing blocks, the download starts behind the next screens.
#[tauri::command]
pub async fn setup_check_pc(app: AppHandle, state: State<'_, Arc<AppState>>, setup: State<'_, SetupState>) -> Result<PcReport, String> {
    let root = state.dir.root.clone();
    let todo = missing(&root, &items());
    // The AMD build does not use nvml: its verdict comes from DXGI and Vulkan.
    let nvidia = match GPU {
        Gpu::Nvidia => query_nvidia(),
        Gpu::Amd => Err("versão AMD".to_string()),
    };
    // Only the AMD build runs on Vulkan (and only it may touch the delay-loaded vulkan-1.dll).
    let vulkan = match GPU {
        Gpu::Amd => vulkan_ready(),
        Gpu::Nvidia => true,
    };
    let report = check_pc(GPU, &nvidia, &query_adapters(), vulkan, free_space(&root), required_free(&todo));
    if !report.blocked {
        if todo.is_empty() {
            let done = Progress { done: 0, total: 0, label: String::new(), phase: Phase::Done };
            let _ = app.emit("setup://progress", done);
        } else {
            setup.start_download(&app, root);
        }
    }
    Ok(report)
}

/// "Tentar de novo" after a failed download.
#[tauri::command]
pub fn setup_retry_download(app: AppHandle, state: State<'_, Arc<AppState>>, setup: State<'_, SetupState>) {
    setup.start_download(&app, state.dir.root.clone());
}

/// The VB-Cable output, once it is installed.
#[tauri::command]
pub async fn setup_find_cable() -> Option<String> {
    list_devices().into_iter().find(|d| d.output && d.name.to_uppercase().contains("CABLE INPUT")).map(|d| d.name)
}

#[derive(Serialize)]
pub struct SetupDevices {
    inputs: Vec<String>,
    outputs: Vec<String>,
    /// Preselected: the saved mic, else Windows' default input.
    mic: String,
    /// Preselected: the saved headset, else Windows' default output; "" when that is the CABLE.
    headset: String,
    default_output_is_cable: bool,
}

#[tauri::command]
pub async fn setup_devices(state: State<'_, Arc<AppState>>) -> Result<SetupDevices, String> {
    let settings = current_settings(&state)?;
    let all = list_devices();
    let (def_in, def_out) = default_device_names();
    let mic = resolve_device(&settings.mic, false, &all, def_in.as_deref()).unwrap_or_default();
    let headset = resolve_device(&settings.headset, true, &all, def_out.as_deref()).unwrap_or_default();
    let names = |keep: fn(&rrt_engine::devices::DeviceInfo) -> bool| all.iter().filter(|d| keep(d)).map(|d| d.name.clone()).collect();
    Ok(SetupDevices {
        inputs: names(|d| d.input),
        outputs: names(|d| d.output),
        mic,
        headset: if is_cable(&headset) { String::new() } else { headset },
        default_output_is_cable: def_out.as_deref().is_some_and(is_cable),
    })
}

/// Some(mic): the bar of the mic screen follows it (`setup://level`, every 50 ms). None: stops.
#[tauri::command]
pub async fn setup_meter(app: AppHandle, setup: State<'_, SetupState>, mic: Option<String>) -> Result<(), String> {
    setup.stop_meter();
    let Some(mic) = mic else { return Ok(()) };
    let stop = Arc::new(AtomicBool::new(false));
    *setup.meter.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop.clone());
    let (opened_tx, opened_rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("setup-meter".into())
        .spawn(move || {
            let recorder = match Recorder::open(&mic, 1.0) {
                Ok(recorder) => {
                    let _ = opened_tx.send(Ok(()));
                    recorder
                }
                Err(e) => {
                    let _ = opened_tx.send(Err(e.to_string()));
                    return;
                }
            };
            while !stop.load(Ordering::SeqCst) {
                let _ = app.emit("setup://level", recorder.level());
                std::thread::sleep(LEVEL_EVERY);
            }
        })
        .map_err(|e| e.to_string())?;
    opened_rx.recv().unwrap_or_else(|_| Err("o microfone não abriu".into()))
}

/// A beep on the chosen headset only, on a stream of its own. Never the CABLE.
#[tauri::command]
pub async fn setup_test_beep(headset: String, volume: f32) -> Result<(), String> {
    if is_cable(&headset) {
        return Err(BEEP_ON_CABLE.into());
    }
    test_beep(&headset, volume).map_err(|e| e.to_string())
}

/// After the downloads: loads the models (at most once per run).
#[tauri::command]
pub fn setup_start_engine(app: AppHandle, state: State<'_, Arc<AppState>>) {
    spawn_engine(&app, &state);
}

/// The final test: T works with this window focused and plays only on the headset.
#[tauri::command]
pub fn setup_arm_test(state: State<'_, Arc<AppState>>, on: bool) {
    state.test_armed.store(on, Ordering::SeqCst);
}

/// "Pronto": the first run is not shown again.
#[tauri::command]
pub async fn setup_finish(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.test_armed.store(false, Ordering::SeqCst);
    let mut settings = current_settings(&state)?;
    settings.setup_done = true;
    apply_settings(&app, &state, settings).map(|_| ())
}

/// "Fechar" on a PC that cannot run the translator.
#[tauri::command]
pub fn setup_quit(app: AppHandle) {
    app.exit(0);
}

/// One of the fixed links (VB-Cable site, NVIDIA drivers, Windows sound settings).
#[tauri::command]
pub fn open_link(target: LinkTarget) -> Result<(), String> {
    links::open(target)
}
