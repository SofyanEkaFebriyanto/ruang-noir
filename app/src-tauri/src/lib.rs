mod alert;
mod backup;
mod bridge;
mod quota;

use tauri::State;
#[cfg(desktop)]
use tauri::{Emitter, LogicalPosition, LogicalSize, Manager};

/// Tinggi toolbar panel di UI utama. Panel Muse selalu mulai di bawahnya
/// supaya tombol Tutup / ganti agent / Reload tidak pernah tertutup panel.
#[cfg(desktop)]
const TOOLBAR_H: f64 = 52.0;

#[cfg(desktop)]
fn panel_geometry(window: &tauri::Window) -> Result<(LogicalPosition<f64>, LogicalSize<f64>), String> {
    let size = window.inner_size().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let width = size.width as f64 / scale;
    let height = size.height as f64 / scale;
    let panel_w = if width < 700.0 {
        width
    } else if width < 1280.0 {
        540.0_f64.min(width * 0.85)
    } else {
        540.0_f64.min(width * 0.45)
    };
    Ok((
        LogicalPosition::new(width - panel_w, TOOLBAR_H),
        LogicalSize::new(panel_w, (height - TOOLBAR_H).max(0.0)),
    ))
}

#[tauri::command]
async fn open_panel(
    #[cfg_attr(not(desktop), allow(unused_variables))] app: tauri::AppHandle,
    #[cfg_attr(not(desktop), allow(unused_variables))] registry: State<'_, bridge::AgentRegistry>,
    #[cfg_attr(not(desktop), allow(unused_variables))] agent: String,
) -> Result<(), String> {
    #[cfg(desktop)]
    {
        return open_panel_inner(app, &registry, agent).await;
    }
    #[cfg(not(desktop))]
    {
        Err("panel Muse hanya tersedia di desktop".into())
    }
}

#[cfg(desktop)]
pub(crate) async fn open_panel_inner(
    app: tauri::AppHandle,
    registry: &bridge::AgentRegistry,
    agent: String,
) -> Result<(), String> {
    if !registry.contains(&agent) {
        return Err("agent tidak dikenal".into());
    }
    let window = app
        .get_window("main")
        .ok_or("jendela utama tidak ada")?;
    for other in registry.list() {
        if other != agent {
            if let Some(wv) = app.get_webview(&format!("panel-{other}")) {
                let _ = wv.close();
            }
        }
    }
    let label = format!("panel-{agent}");
    let (pos, size) = panel_geometry(&window)?;
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.set_position(pos);
        let _ = wv.set_size(size);
        wv.show().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let data_dir = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("profiles")
        .join(&agent);
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    let url: tauri::Url = "https://muse.ai".parse().unwrap();
    let agent_for_cb = agent.clone();
    window
        .add_child(
            tauri::webview::WebviewBuilder::new(&label, tauri::WebviewUrl::External(url))
                .data_directory(data_dir)
                // Panel hanya boleh navigasi di muse.ai dan subdomainnya.
                // Tautan keluar dari sesi Muse tidak membuka situs lain di
                // dalam panel berprofile login.
                .on_navigation(|url| {
                    if url.scheme() == "about" {
                        return true;
                    }
                    url.scheme() == "https"
                        && url
                            .host_str()
                            .map(|h| h == "muse.ai" || h.ends_with(".muse.ai"))
                            .unwrap_or(false)
                })
                .on_document_title_changed(move |wv, title| {
                    if let Some(payload) = bridge::parse_bridge_title(&agent_for_cb, &title) {
                        let _ = wv.app_handle().emit("rn-bridge", payload);
                    }
                }),
            pos,
            size,
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn close_panels(
    #[cfg_attr(not(desktop), allow(unused_variables))] app: tauri::AppHandle,
    #[cfg_attr(not(desktop), allow(unused_variables))] registry: State<'_, bridge::AgentRegistry>,
) -> Result<(), String> {
    #[cfg(desktop)]
    for agent in registry.list() {
        if let Some(wv) = app.get_webview(&format!("panel-{agent}")) {
            let _ = wv.close();
        }
    }
    Ok(())
}

#[tauri::command]
async fn reload_panel(
    #[cfg_attr(not(desktop), allow(unused_variables))] app: tauri::AppHandle,
    #[cfg_attr(not(desktop), allow(unused_variables))] registry: State<'_, bridge::AgentRegistry>,
    #[cfg_attr(not(desktop), allow(unused_variables))] agent: String,
) -> Result<(), String> {
    #[cfg(desktop)]
    {
        if !registry.contains(&agent) {
            return Err("agent tidak dikenal".into());
        }
        return match app.get_webview(&format!("panel-{agent}")) {
            Some(wv) => wv.reload().map_err(|e| e.to_string()),
            None => Err("panel belum terbuka".into()),
        };
    }
    #[cfg(not(desktop))]
    {
        Err("panel Muse hanya tersedia di desktop".into())
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(bridge::AgentRegistry::default())
        .manage(bridge::WakeCooldown::default())
        .manage(bridge::AlertRegistry::default())
        .manage(bridge::QuotaRegistry::default())
        .setup(|#[cfg_attr(not(desktop), allow(unused_variables))] app| {
            #[cfg(desktop)]
            {
                let handle = app.handle().clone();
                if let Some(window) = app.get_window("main") {
                    let win = window.clone();
                    window.on_window_event(move |event| {
                        if let tauri::WindowEvent::Resized(_) = event {
                            if let Ok((pos, size)) = panel_geometry(&win) {
                                let reg = handle.state::<bridge::AgentRegistry>();
                                for agent in reg.list() {
                                    if let Some(wv) = handle.get_webview(&format!("panel-{agent}")) {
                                        let _ = wv.set_position(pos);
                                        let _ = wv.set_size(size);
                                    }
                                }
                            }
                        }
                    });
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            open_panel,
            close_panels,
            reload_panel,
            bridge::set_agents,
            bridge::get_agents,
            bridge::wake_agent,
            bridge::probe_panel,
            bridge::check_quota,
            bridge::check_tasks,
            bridge::read_chat,
            bridge::process_alert_step,
            bridge::record_quota,
            bridge::best_agent,
            bridge::seal_backup_file,
            bridge::open_backup_file
        ])
        .run(tauri::generate_context!())
        .expect("gagal menjalankan Ruang Noir");
}
