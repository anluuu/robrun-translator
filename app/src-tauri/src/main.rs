// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine_host;

fn main() {
    tauri::Builder::default()
        .manage(engine_host::AppState::new())
        .invoke_handler(tauri::generate_handler![
            engine_host::ui_ready,
            engine_host::get_profiles,
            engine_host::list_voices,
            engine_host::select_profile,
            engine_host::save_profile,
            engine_host::delete_profile,
            engine_host::preview_voice,
            engine_host::test_voice_start,
            engine_host::test_voice_stop,
        ])
        .run(tauri::generate_context!())
        .expect("failed to start the window");
}
