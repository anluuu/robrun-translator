// No console window in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_swap;
mod engine_host;
mod overlay;
mod setup_flow;
mod setup_host;

fn main() {
    tauri::Builder::default()
        .manage(engine_host::AppState::new())
        .manage(setup_host::SetupState::default())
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
            setup_host::setup_check_pc,
            setup_host::setup_retry_download,
            setup_host::setup_find_cable,
            setup_host::setup_devices,
            setup_host::setup_meter,
            setup_host::setup_test_beep,
            setup_host::setup_start_engine,
            setup_host::setup_arm_test,
            setup_host::setup_finish,
            setup_host::setup_quit,
            setup_host::open_link,
        ])
        .on_window_event(engine_host::on_window_event)
        .run(tauri::generate_context!())
        .expect("failed to start the window");
}
