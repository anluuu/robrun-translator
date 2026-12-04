// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_swap;
mod engine_host;
mod overlay;
mod setup_flow;

fn main() {
    tauri::Builder::default()
        .manage(engine_host::AppState::new())
        .setup(|app| {
            overlay::prepare(app.handle());
            Ok(())
        })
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
            engine_host::get_translation,
            engine_host::set_translation,
            engine_host::get_sounds,
            engine_host::add_sound,
            engine_host::remove_sound,
            engine_host::set_sound_key,
            engine_host::hide_main,
            engine_host::preview_sound,
            engine_host::stop_sound,
            engine_host::get_settings,
            engine_host::list_audio_devices,
            engine_host::set_settings,
            engine_host::get_glossary,
            engine_host::set_glossary,
        ])
        .on_window_event(engine_host::on_window_event)
        .run(tauri::generate_context!())
        .expect("failed to start the window");
}
