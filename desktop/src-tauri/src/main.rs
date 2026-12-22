#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod bookmarks;
mod cover_images;
mod downloads_bridge;
mod find;
mod heatmap_bridge;
mod local_reader;
mod management;
mod online_reader;
mod power;
mod preview_store;
mod read_aloud_bridge;
mod reading_stats_bridge;
mod shelf_tools;
mod startup;
mod summary_bridge;

fn legacy_launch_args(
    args: impl IntoIterator<Item = std::ffi::OsString>,
) -> Option<Vec<std::ffi::OsString>> {
    let mut args = args.into_iter().collect::<Vec<_>>();
    if !args.iter().any(|arg| arg == "--legacy-egui") {
        return None;
    }
    args.retain(|arg| arg != "--legacy-egui");
    Some(args)
}

fn main() {
    use tauri::Manager;

    tauri::Builder::default()
        .setup(|app| {
            if let Some(args) = legacy_launch_args(std::env::args_os().skip(1)) {
                let legacy = app
                    .path()
                    .resource_dir()?
                    .join("bin")
                    .join(format!("qidu-legacy{}", std::env::consts::EXE_SUFFIX));
                if !legacy.is_file() {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        "bundled legacy reader is missing",
                    )
                    .into());
                }
                std::process::Command::new(legacy).args(args).spawn()?;
                app.handle().exit(0);
                return Ok(());
            }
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
            app.manage(power::PowerSession::default());
            app.get_webview_window("main")
                .expect("main window is configured")
                .show()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            local_reader::local_shelf,
            local_reader::local_chapter,
            local_reader::save_local_position,
            local_reader::save_reading_settings,
            management::reading_storage_usage,
            management::set_export_directory,
            heatmap_bridge::set_chapter_read,
            heatmap_bridge::ai_settings_get,
            heatmap_bridge::ai_settings_save,
            heatmap_bridge::ai_settings_probe,
            heatmap_bridge::heatmap_state,
            heatmap_bridge::heatmap_start,
            heatmap_bridge::heatmap_cancel,
            heatmap_bridge::heatmap_shutdown,
            summary_bridge::chapter_summary_state,
            summary_bridge::chapter_summary_start,
            summary_bridge::chapter_summary_cancel,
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
            read_aloud_bridge::read_aloud_set_speed,
            read_aloud_bridge::read_aloud_set_sleep_timer,
            read_aloud_bridge::read_aloud_stop,
            downloads_bridge::download_task_state,
            downloads_bridge::download_offline_chapter,
            downloads_bridge::start_chapter_audio_export,
            downloads_bridge::start_book_text_download,
            downloads_bridge::start_txt_export,
            downloads_bridge::start_book_audio_export,
            downloads_bridge::download_task_cancel,
            downloads_bridge::download_task_dismiss,
            downloads_bridge::download_task_shutdown,
            downloads_bridge::pick_audio_export_file,
            downloads_bridge::pick_audio_export_folder,
            downloads_bridge::pick_txt_export_file,
            reading_stats_bridge::observe_reader_activity,
            reading_stats_bridge::reading_stats_flush,
            reading_stats_bridge::reading_weekly_report,
            power::power_state,
            power::power_set_active
        ])
        .build(tauri::generate_context!())
        .expect("could not build the Qidu desktop preview")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                if let Err(error) = app.state::<power::PowerSession>().set_active(false) {
                    eprintln!("{error}");
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_switch_is_removed_and_other_arguments_are_forwarded() {
        let args = legacy_launch_args([
            "--legacy-egui".into(),
            "--open".into(),
            "book.epub".into(),
            "--legacy-egui".into(),
        ]);
        assert_eq!(args, Some(vec!["--open".into(), "book.epub".into()]));
        assert_eq!(legacy_launch_args(["--open".into()]), None);
    }
}
