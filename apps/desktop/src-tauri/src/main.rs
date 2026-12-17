#[cfg(not(target_os = "macos"))]
compile_error!("next-nle desktop supports macOS only");

mod backend;
mod commands;
mod director_cli;
mod director_commands;
mod director_openai;
mod director_secrets;
mod startup;
use tauri::Manager;
#[cfg(test)]
mod m3_native_tests;
#[cfg(test)]
mod m4_native_tests;
#[cfg(test)]
mod startup_tests;
#[cfg(test)]
mod tests;

fn main() {
    tauri::Builder::default()
        .manage(backend::ManagedBackend::default())
        .invoke_handler(tauri::generate_handler![
            commands::project_create,
            commands::project_open,
            commands::project_save,
            commands::get_snapshot,
            commands::dispatch,
            commands::dispatch_v12,
            commands::dispatch_v13,
            commands::dispatch_batch,
            commands::undo,
            commands::redo,
            commands::media_probe,
            commands::media_import_probe,
            commands::media_proxy_prepare,
            commands::render_frame,
            commands::start_exports,
            commands::job_status,
            commands::capture_motion_window,
            commands::quality_audit,
            commands::media_cache_ingest,
            commands::media_cache_ingest_v13,
            commands::motion_webscene_render,
            commands::motion_template_bake,
            commands::motion_composite_compile,
            commands::perception_capabilities_get,
            commands::perception_runs_analyze,
            commands::perception_cues_suggest,
            commands::perception_variants_evaluate_matrix,
            commands::perception_runs_record,
            director_commands::director_get_config,
            director_commands::director_set_config,
            director_commands::director_test_connection,
            director_commands::director_list_turns,
            director_commands::director_start_turn,
            director_commands::director_stop_turn,
            director_commands::director_approve_turn,
            director_commands::director_undo_turn,
            director_commands::director_reject_turn
        ])
        .setup(|app| {
            let startup_error = |error: backend::NativeError| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("{}: {}", error.code, error.message),
                )
            };
            let target = startup::resolve(
                std::env::args_os().skip(1),
                |name| std::env::var_os(name),
                &app.path().app_data_dir()?,
            )
            .map_err(startup_error)?;
            startup::bootstrap(
                &target,
                &app.state::<backend::ManagedBackend>(),
                Some(commands::jobs(app.handle().clone())),
            )
            .map_err(startup_error)?;
            app.manage(director_commands::DirectorState::new(
                app.path().app_data_dir()?,
            ));
            let dev_origin = if tauri::is_dev() {
                app.config()
                    .build
                    .dev_url
                    .as_ref()
                    .map(|url| url.origin().ascii_serialization())
            } else {
                None
            };
            let script = startup::initialization_script(&target, dev_origin.as_deref())
                .map_err(startup_error)?;
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|window| window.label == "main")
                .ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "main window configuration missing",
                    )
                })?;
            tauri::WebviewWindowBuilder::from_config(app, config)?
                .on_navigation(move |url| match dev_origin.as_deref() {
                    Some(origin) => url.origin().ascii_serialization() == origin,
                    None => {
                        url.scheme() == "tauri"
                            && url.host_str() == Some("localhost")
                            && url.port().is_none()
                    }
                })
                .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
                .initialization_script(script)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to run next-nle desktop shell");
}
