#[cfg(not(target_os = "macos"))]
compile_error!("next-nle desktop supports macOS only");

mod backend;
mod commands;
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
            commands::dispatch_batch,
            commands::undo,
            commands::redo,
            commands::media_probe,
            commands::media_import_probe,
            commands::render_frame,
            commands::start_exports,
            commands::job_status,
            commands::capture_motion_window,
            commands::quality_audit
        ])
        .run(tauri::generate_context!())
        .expect("failed to run next-nle desktop shell");
}
