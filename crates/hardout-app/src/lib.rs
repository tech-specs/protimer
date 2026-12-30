mod commands;
mod lan;
mod runtime;
mod sleep;
mod state;
mod windows;

use state::AppState;
use tauri::http::{header, Response, StatusCode};
use tauri::{Manager, RunEvent, WindowEvent};

/// Sniff the handful of image formats a logo can be.
fn mime_for(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() > 11 && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        // SVG and anything text-ish.
        "image/svg+xml"
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let data_dir = dirs::data_dir().unwrap_or_else(std::env::temp_dir);
    let autosave_dir = data_dir.join("HardOut").join("autosave");
    // Where the development builds from before the rename kept theirs.
    let old_autosave_dir = data_dir.join("ProTimer").join("autosave");

    let app_state = AppState::new(autosave_dir.clone());
    // Offer recovery if a session did not exit cleanly. With one in both
    // folders, the old one waits for the next launch rather than being dropped.
    *crate::state::relock(&app_state.recovery) = [autosave_dir, old_autosave_dir]
        .iter()
        .find_map(|dir| hardout_persist::load_recovery(dir));

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            windows::surface_operator(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(app_state)
        // Logos served from the in-memory project — no temp files on disk.
        .register_uri_scheme_protocol("showasset", |ctx, request| {
            let asset_id = request.uri().path().trim_start_matches('/').to_string();
            let asset_id = urlencoding_decode(&asset_id);
            let state = ctx.app_handle().state::<AppState>();
            let assets = crate::state::relock(&state.assets);
            match assets.get(&asset_id) {
                Some(bytes) => Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, mime_for(bytes))
                    .header(header::CACHE_CONTROL, "no-store")
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                    .body(bytes.clone())
                    .unwrap(),
                None => Response::builder()
                    .status(StatusCode::NOT_FOUND)
                    .body(Vec::new())
                    .unwrap(),
            }
        })
        .on_window_event(|window, event| {
            // A stray Alt-F4/Cmd-W on an output must not kill a live show:
            // hide it instead. The operator closes outputs from the console.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if windows::is_display_window(window.label()) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::dispatch,
            commands::get_snapshot,
            commands::get_config,
            commands::get_rundown,
            commands::get_run_ledger,
            commands::get_time_recovery,
            commands::preview_cuts,
            commands::list_monitors,
            commands::open_output,
            commands::close_output,
            commands::identify_outputs,
            commands::display_ready,
            commands::display_heartbeat,
            commands::frontend_log,
            commands::open_editor,
            commands::display_escape,
            commands::save_project,
            commands::load_project_file,
            commands::read_csv_file,
            commands::read_pasted_rundown,
            commands::export_csv_file,
            commands::upload_logo,
            commands::run_show_preflight,
            commands::check_recovery,
            commands::accept_recovery,
            commands::decline_recovery,
            lan::lan_status,
            lan::start_lan_server,
            lan::stop_lan_server,
        ])
        .setup(|app| {
            runtime::spawn_tick_task(app.handle().clone());
            runtime::spawn_autosave_task(app.handle().clone());
            windows::spawn_monitor_watch(app.handle().clone());
            windows::spawn_display_health_task(app.handle().clone());
            windows::autoopen_from_env(app.handle().clone());
            lan::autostart_from_env(app.handle());
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building HardOut")
        .run(|app, event| match event {
            RunEvent::Exit => {
                // Clean exit: recovery is only for crashes. The rolling
                // autosaves remain as ordinary backups.
                let state = app.state::<AppState>();
                hardout_persist::clear_recovery(&state.autosave_dir);
            }
            // macOS relaunches a running app this way, not as a second process.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => windows::surface_operator(app),
            _ => {}
        });
}

/// Minimal percent-decoding for asset ids (avoid pulling a full URL crate).
fn urlencoding_decode(s: &str) -> String {
    let mut out = Vec::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let decoded = (bytes[i] == b'%' && i + 2 < bytes.len())
            .then(|| {
                let h = (bytes[i + 1] as char).to_digit(16)?;
                let l = (bytes[i + 2] as char).to_digit(16)?;
                Some((h * 16 + l) as u8)
            })
            .flatten();
        match decoded {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}
