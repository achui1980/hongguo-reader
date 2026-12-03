#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod bookmarks;
mod cover_images;
mod downloads_bridge;
mod find;
mod local_reader;
mod online_reader;
mod preview_store;
mod read_aloud_bridge;
mod reading_stats_bridge;
mod shelf_tools;
mod startup;

fn main() {
    use tauri::Manager;

    tauri::Builder::default()
        .setup(|app| {
            let library = startup::open(
                std::env::var_os("QIDU_PREVIEW_LIBRARY_DIR").map(std::path::PathBuf::from),
                hongguo_reader_demo::library::data_root(),
                &app.path()
                    .home_dir()
                    .ok()
                    .map(|home| home.join("Library/Application Support/hongguo-reader-demo"))
                    .into_iter()
                    .collect::<Vec<_>>(),
            );
            app.manage(library.map(std::sync::Arc::new));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            local_reader::local_shelf,
            local_reader::local_chapter,
            local_reader::save_local_position,
            local_reader::save_reading_settings,
            bookmarks::local_bookmarks,
            bookmarks::edit_local_bookmark,
            find::local_find,
            find::cancel_local_find,
            online_reader::online_search,
            online_reader::discovery::online_discovery_options,
            online_reader::discovery::online_browse,
            online_reader::discovery::online_trends,
            online_reader::rankings::online_rankings,
            cover_images::cover_image,
            online_reader::online_book,
            online_reader::online_chapter,
            online_reader::online_pin,
            online_reader::updates::check_online_updates,
            online_reader::clear_online_cache,
            online_reader::save_online_position,
            shelf_tools::shelf_pin_book,
            shelf_tools::shelf_remove_book,
            shelf_tools::shelf_clear_unpinned,
            shelf_tools::shelf_create_group,
            shelf_tools::shelf_rename_group,
            shelf_tools::shelf_delete_group,
            shelf_tools::shelf_move_book_group,
            shelf_tools::prepare_local_import,
            shelf_tools::commit_local_import,
            shelf_tools::cancel_local_import,
            shelf_tools::prepare_source_config,
            shelf_tools::save_source_name,
            shelf_tools::export_library_backup,
            shelf_tools::restore_library_backup,
            read_aloud_bridge::read_aloud_options,
            read_aloud_bridge::read_aloud_state,
            read_aloud_bridge::read_aloud_start,
            read_aloud_bridge::read_aloud_toggle_pause,
            read_aloud_bridge::read_aloud_set_voice,
            read_aloud_bridge::read_aloud_set_sleep_timer,
            read_aloud_bridge::read_aloud_stop,
            downloads_bridge::download_task_state,
            downloads_bridge::download_offline_chapter,
            downloads_bridge::start_chapter_audio_export,
            downloads_bridge::start_book_text_download,
            downloads_bridge::start_book_audio_export,
            downloads_bridge::download_task_cancel,
            downloads_bridge::download_task_dismiss,
            downloads_bridge::download_task_shutdown,
            downloads_bridge::pick_audio_export_file,
            downloads_bridge::pick_audio_export_folder,
            reading_stats_bridge::observe_reader_activity,
            reading_stats_bridge::reading_stats_flush,
            reading_stats_bridge::reading_weekly_report
        ])
        .run(tauri::generate_context!())
        .expect("could not start the Qidu desktop preview");
}
