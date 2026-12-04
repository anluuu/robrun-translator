//! The status window over the game: a pill in the top-right corner that never takes the focus
//! or a click. What it shows comes from the engine's `OverlayModel`; this places and shows it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rrt_engine::EngineError;
use rrt_engine::focus::{FocusRule, FocusWatcher, Foreground};
use rrt_engine::overlay::{OverlayModel, OverlayView};
use rrt_engine::screen::{foreground_work_area, hide_window, never_activate, show_without_activating};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

const LABEL: &str = "overlay";
const TICK: Duration = Duration::from_millis(100);
/// The pill's fade-out in overlay.css; the window hides once it is over.
const FADE: Duration = Duration::from_millis(150);
const WIDTH: f64 = 320.0;
const HEIGHT: f64 = 48.0;
const MARGIN: f64 = 12.0;

/// Once, at startup: clicks go through to the game, and the window can never be activated.
pub fn prepare(app: &AppHandle) {
    let Some(window) = app.get_webview_window(LABEL) else { return };
    let _ = window.set_ignore_cursor_events(true);
    if let Ok(hwnd) = window.hwnd() {
        never_activate(hwnd.0 as isize);
    }
}

/// Every 100 ms: tells the main window who has the focus (`engine://focus`, on change) and
/// shows, updates or hides the pill. It shows only where the focus rule lets the keys work,
/// and never over the app's own window.
pub fn spawn_status_thread(
    app: &AppHandle,
    rule: Arc<FocusRule>,
    model: Arc<Mutex<OverlayModel>>,
) -> Result<(), EngineError> {
    let app = app.clone();
    std::thread::Builder::new()
        .name("status".into())
        .spawn(move || {
            let window = app.get_webview_window(LABEL);
            let mut watcher = FocusWatcher::new(rule.clone());
            let (mut last_focus, mut last_view): (Option<Foreground>, Option<OverlayView>) = (None, None);
            let mut hide_at: Option<Instant> = None;
            loop {
                let now = Instant::now();
                let focus = watcher.foreground();
                if last_focus != Some(focus) {
                    let _ = app.emit("engine://focus", focus);
                    last_focus = Some(focus);
                }
                let may_show = rule.allows(focus) && focus != Foreground::App;
                let view = model.lock().unwrap_or_else(|e| e.into_inner()).view(now, may_show);
                if view != last_view {
                    let _ = app.emit_to(LABEL, "overlay://view", &view);
                    if let Some(window) = &window {
                        match (&last_view, &view) {
                            (None, Some(_)) => {
                                hide_at = None;
                                show(window);
                            }
                            (Some(_), Some(_)) => hide_at = None,
                            // The game lost the focus: gone at once. Otherwise it fades out.
                            (Some(_), None) if !may_show => {
                                hide_at = None;
                                hide(window);
                            }
                            (Some(_), None) => hide_at = Some(now + FADE),
                            (None, None) => {}
                        }
                    }
                    last_view = view;
                }
                if let (Some(at), Some(window)) = (hide_at, &window)
                    && now >= at
                {
                    hide_at = None;
                    hide(window);
                }
                std::thread::sleep(TICK);
            }
        })
        .map(|_| ())
        .map_err(|e| EngineError::Device(format!("thread da janelinha: {e}")))
}

/// Top-right of the monitor the game is on, then shown without activation (the game keeps the
/// focus).
fn show(window: &WebviewWindow) {
    if let Some(area) = foreground_work_area() {
        let s = area.scale;
        let (w, h) = ((WIDTH * s).round(), (HEIGHT * s).round());
        let x = area.right as f64 - (MARGIN * s).round() - w;
        let y = area.top as f64 + (MARGIN * s).round();
        let _ = window.set_size(PhysicalSize::new(w as u32, h as u32));
        let _ = window.set_position(PhysicalPosition::new(x as i32, y as i32));
    }
    if let Ok(hwnd) = window.hwnd() {
        show_without_activating(hwnd.0 as isize);
    }
}

/// Hidden the same way it was shown (see `hide_window`): never through Tauri's `hide()`.
fn hide(window: &WebviewWindow) {
    if let Ok(hwnd) = window.hwnd() {
        hide_window(hwnd.0 as isize);
    }
}
