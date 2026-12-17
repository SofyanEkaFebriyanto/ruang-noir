mod alert;
mod backup;
mod bridge;
mod quota;

use tauri::{Emitter, LogicalPosition, LogicalSize, Manager};

pub(crate) const AGENTS: [&str; 6] = ["rakit", "gaet", "kulik", "sebar", "noir", "rancang"];
/// Tinggi toolbar panel di UI utama. Panel Muse selalu mulai di bawahnya
/// supaya tombol Tutup / ganti agent / Reload tidak pernah tertutup panel.
const TOOLBAR_H: f64 = 52.0;

fn panel_geometry(window: &tauri::Window) -> Result<(LogicalPosition<f64>, LogicalSize<f64>), String> {
    let size = window.inner_size().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let width = size.width as f64 / scale;
    let height = size.height as f64 / scale;
    // Sama seperti --panel-w di CSS, tiga rezim:
    // di bawah 700 full width, 700 sampai 1279 drawer maks 540px / 85vw
    // menimpa ruang tim, 1280 ke atas panel kanan maks 540px / 45vw.
    // 480px lama terlalu sempit, isi panel Muse kepotong (audit Rancang).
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
async fn open_panel(app: tauri::AppHandle, agent: String) -> Result<(), String> {
    open_panel_inner(app, agent).await
}

pub(crate) async fn open_panel_inner(app: tauri::AppHandle, agent: String) -> Result<(), String> {
    if !AGENTS.contains(&agent.as_str()) {
        return Err("agent tidak dikenal".into());
    }
    let window = app
        .get_window("main")
        .ok_or("jendela utama tidak ada")?;
    // Hancurkan panel agent lain, bukan sekadar disembunyikan: webview yang
    // di-hide proses webnya tetap hidup dan makan RAM/CPU. Login tiap agent
    // tetap tersimpan di folder profile masing-masing, jadi aman dihancurkan.
    // Hasilnya cuma satu panel Muse yang hidup dalam satu waktu.
    for other in AGENTS {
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
    window
        .add_child(
            {
                let agent_for_cb = agent.clone();
                tauri::webview::WebviewBuilder::new(&label, tauri::WebviewUrl::External(url))
                    .data_directory(data_dir)
                    .on_document_title_changed(move |wv, title| {
                        if let Some(payload) = bridge::parse_bridge_title(&agent_for_cb, &title) {
                            let _ = wv.app_handle().emit("rn-bridge", payload);
                        }
                    })
            },
            pos,
            size,
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn close_panels(app: tauri::AppHandle) -> Result<(), String> {
    // Tutup = hancurkan webview-nya sekalian, biar beban WebKitGTK lepas.
    // Buka lagi nanti login tetap ada dari folder profile agent itu.
    for agent in AGENTS {
        if let Some(wv) = app.get_webview(&format!("panel-{agent}")) {
            let _ = wv.close();
        }
    }
    Ok(())
}

#[tauri::command]
async fn reload_panel(app: tauri::AppHandle, agent: String) -> Result<(), String> {
    if !AGENTS.contains(&agent.as_str()) {
        return Err("agent tidak dikenal".into());
    }
    match app.get_webview(&format!("panel-{agent}")) {
        Some(wv) => wv.reload().map_err(|e| e.to_string()),
        None => Err("panel belum terbuka".into()),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .manage(bridge::WakeCooldown::default())
        .setup(|app| {
            // Panel mengikuti ukuran jendela: tiap resize, panel yang hidup
            // dipasang ulang ke geometri yang benar di bawah toolbar.
            // (auto_resize bawaan menggeser panel menutupi toolbar.)
            let handle = app.handle().clone();
            if let Some(window) = app.get_window("main") {
                let win = window.clone();
                window.on_window_event(move |event| {
                    if let tauri::WindowEvent::Resized(_) = event {
                        if let Ok((pos, size)) = panel_geometry(&win) {
                            for agent in AGENTS {
                                if let Some(wv) = handle.get_webview(&format!("panel-{agent}")) {
                                    let _ = wv.set_position(pos);
                                    let _ = wv.set_size(size);
                                }
                            }
                        }
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![open_panel, close_panels, reload_panel, bridge::wake_agent, bridge::probe_panel, bridge::check_quota, bridge::check_tasks])
        .run(tauri::generate_context!())
        .expect("gagal menjalankan Ruang Noir");
}
