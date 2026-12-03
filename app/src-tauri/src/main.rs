// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine_host;

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![engine_host::ui_ready])
        .run(tauri::generate_context!())
        .expect("failed to start the window");
}
