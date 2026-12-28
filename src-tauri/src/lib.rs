pub mod commands;
pub mod db;
pub mod errors;
pub mod models;
pub mod services;
#[cfg(target_os = "windows")]
mod window_state;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(commands::external_import::ExternalImportState::from_startup_args())
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            commands::external_import::receive_launch(app, args, &cwd);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fs::init())
        .manage(commands::scan::FileWatcherState {
            inner: std::sync::Mutex::new(None),
        })
        .manage(commands::deduplication::DedupState::default())
        .manage(commands::cleanup::CleanupState::default())
        .manage(commands::migration::MigrationState::default())
        .manage(commands::ingestion::IngestionState::default())
        .manage(commands::repair::LibraryRepairState::default())
        .manage(commands::hub_updates::HubUpdateCheckState::default())
        .setup(|app| {
            // Initialize database scoped to the active VAM instance
            let app_data_dir = app.path().app_data_dir()?;
            let settings = commands::settings::read_settings_file(&app_data_dir.join("settings.json")).unwrap_or_default();
            #[cfg(target_os = "windows")]
            if let Some(window) = app.get_webview_window("main") {
                window_state::apply_native_frame(&window);
                window_state::theme(app.handle(), &settings.theme);
                window_state::install(window, app_data_dir.join("window-state.json"));
            }
            let active_root = settings.vam_root_path;
            let database = db::init_db_for_instance(&app_data_dir, active_root.as_deref())
                .expect("Failed to initialize database");

            // Run auto-purge for expired trash on startup
            let _ = database.with_conn(|conn| {
                if let Ok(count) = commands::deduplication::purge_expired_trash_internal(conn) {
                    if count > 0 {
                        log::info!("Auto-purged {} expired trash files on startup.", count);
                    }
                }
                Ok(())
            });

            // Store database as managed state
            app.manage(database);
            commands::cleanup::startup_maintenance(app.handle().clone());
            services::scene_browser_index::schedule_sync(app.handle());

            // Initialize background downloader manager
            let downloader = std::sync::Arc::new(services::downloader::DownloadManager::new(
                app.handle().clone(),
            ));
            services::downloader::start_download_worker(
                app.handle().clone(),
                std::sync::Arc::clone(&downloader),
            );
            app.manage(downloader);

            log::info!("VAM Library initialized. Database at: {:?}", app_data_dir);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::cleanup::list_cleanup_marks,
            commands::cleanup::update_cleanup_marks,
            commands::cleanup::preview_resource_cleanup,
            commands::cleanup::cancel_resource_cleanup,
            commands::cleanup::execute_resource_cleanup,
            commands::cleanup::list_resource_cleanup_batches,
            commands::cleanup::restore_resource_cleanup_batch,
            commands::cleanup::delete_resource_cleanup_batch,
            commands::cleanup::extend_resource_cleanup_batch,
            commands::cleanup::get_cleanup_policy,
            commands::cleanup::save_cleanup_policy,
            commands::cleanup::get_cleanup_index_status,
            commands::cleanup::get_cleanup_health,
            commands::game_content::list_game_contents,
            commands::game_content::get_game_content_detail,
            commands::game_content::list_package_scene_contents,
            commands::game_content::launch_game_scene,
            commands::game_content::save_game_scene_appearance,
            commands::game_content::get_game_content_image,
            commands::game_content::copy_game_presets,
            commands::game_content::set_game_scene_favorite,
            commands::game_content::list_favorite_package_ids,
            commands::game_content::rename_game_preset,
            commands::game_content::set_game_scene_name,
            commands::game_mods::get_scene_browser_mod_status,
            commands::game_mods::install_scene_browser_mod,
            commands::game_mods::uninstall_scene_browser_mod,
            commands::scan::scan_vam_directory,
            commands::scan::validate_vam_directory,
            commands::scan::start_file_watcher,
            commands::scan::stop_file_watcher,
            commands::packages::get_dashboard_stats,
            commands::packages::find_corrupted_packages,
            commands::repair::preview_library_repair,
            commands::repair::execute_library_repair,
            commands::packages::list_packages,
            commands::packages::get_package_summary,
            commands::library_query::query_packages_page,
            commands::library_query::get_library_statistics,
            commands::packages::quick_delete_package,
            commands::packages::open_package_in_explorer,
            commands::packages::open_path_in_explorer,
            commands::packages::list_package_folders,
            commands::packages::list_all_tags,
            commands::packages::set_package_tags,
            commands::packages::batch_update_package_tags,
            commands::profiles::set_packages_enabled,
            commands::profiles::enable_all_packages,
            commands::profiles::list_scene_profiles,
            commands::profiles::save_scene_profile,
            commands::profiles::delete_scene_profile,
            commands::profiles::preview_scene_profile,
            commands::profiles::apply_scene_profile,
            commands::profiles::get_last_profile_snapshot,
            commands::profiles::rollback_last_scene_profile,
            commands::packages::get_scene_preview,
            commands::packages::get_package_thumbnail,
            commands::packages::get_package_thumbnails,
            commands::packages::list_package_images,
            commands::packages::list_package_contents,
            commands::packages::get_package_image,
            commands::packages::clear_thumbnail_cache,
            commands::dependency::get_dependency_graph,
            commands::dependency::get_package_dependency_relations,
            commands::dependency::get_reverse_dependencies,
            commands::dependency::find_missing_dependencies,
            commands::deduplication::scan_for_duplicates,
            commands::deduplication::cancel_dedup_scan,
            commands::deduplication::get_duplicate_groups,
            commands::deduplication::execute_cleanup,
            commands::deduplication::list_cleanup_trash,
            commands::deduplication::restore_cleanup_trash_item,
            commands::deduplication::delete_cleanup_trash_item,
            commands::deduplication::empty_cleanup_trash,
            commands::migration::preview_migration,
            commands::ingestion::preview_ingestion,
            commands::ingestion::cancel_ingestion_preview,
            commands::ingestion::get_ingestion_resource,
            commands::ingestion::execute_ingestion,
            commands::external_import::take_external_import_requests,
            commands::migration::execute_migration,
            commands::migration::rollback_migration,
            commands::migration::rollback_all_migrations,
            commands::migration::collect_scene_dependencies,
            commands::on_demand::list_on_demand_plans,
            commands::on_demand::save_on_demand_plans,
            commands::on_demand::migrate_on_demand_library,
            commands::on_demand::restore_on_demand_library,
            commands::on_demand::apply_on_demand_plan,
            commands::on_demand::launch_vam_direct,
            commands::on_demand::launch_vam_config,
            commands::settings::get_settings,
            commands::settings::save_settings,
            commands::settings::set_app_language,
            commands::settings::save_vam_instances,
            commands::settings::save_hub_auth_cookie,
            commands::settings::get_install_context,
            commands::settings::clear_local_database,
            commands::app_update::check_app_update,
            commands::vam_prefs::read_vam_prefs,
            commands::vam_prefs::save_vam_prefs,
            commands::hub::fetch_hub_package_info,
            commands::hub::fetch_hub_package_info_basic,
            commands::hub::get_hub_login_status,
            commands::hub::verify_hub_login_status,
            commands::hub::browse_hub_packages,
            commands::hub::download_hub_file,
            commands::hub_updates::check_hub_updates,
            commands::hub_updates::cancel_hub_update_check,
            commands::hub_updates::list_hub_update_ignores,
            commands::hub_updates::set_hub_update_ignore,
            commands::hub_updates::remove_hub_update_ignore,
            commands::download::get_download_queue,
            commands::download::add_to_download_queue,
            commands::download::pause_download,
            commands::download::resume_download,
            commands::download::cancel_download,
            commands::download::retry_download,
            commands::download::clear_completed_downloads,
            commands::download::set_download_settings,
            commands::download::resolve_hub_dependencies,
            commands::download::cancel_hub_dependency_resolution,
            commands::share::get_share_preview,
            commands::share::get_batch_share_preview,
            commands::share::export_share_zip,
            commands::share::export_batch_share_zip,
            commands::share::export_installed_packages,
            commands::share::analyze_external_dependency_source,
            commands::unpack::analyze_archive,
            commands::unpack::execute_unpack,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
