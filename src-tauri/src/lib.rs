mod auth;
mod content;
mod instances;
mod java;
mod launch;
mod loaders;
mod mc;
mod modpack;
mod skins;
mod util;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let _ = app.handle().plugin(tauri_plugin_updater::Builder::new().build());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            util::get_config,
            util::save_config_cmd,
            util::system_ram,
            util::set_background,
            mc::get_versions,
            instances::list_instances,
            instances::create_instance,
            instances::delete_instance,
            launch::launch,
            modpack::import_modpack,
            auth::add_offline,
            auth::ms_device_start,
            auth::ms_device_finish,
            auth::elyby_login,
            auth::remove_account,
            auth::select_account,
            skins::skin_preview,
            skins::list_skins,
            skins::upload_skin,
            skins::apply_skin,
            skins::delete_skin,
            content::search_content,
            content::install_content,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tata Launcher");
}
