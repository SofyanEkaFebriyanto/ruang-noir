use tauri::{LogicalPosition, LogicalSize, Manager};

const AGENTS: [&str; 5] = ["rakit", "gaet", "kulik", "sebar", "noir"];

#[tauri::command]
async fn open_panel(app: tauri::AppHandle, agent: String) -> Result<(), String> {
    if !AGENTS.contains(&agent.as_str()) {
        return Err("agent tidak dikenal".into());
    }
    let window = app
        .get_window("main")
        .ok_or("jendela utama tidak ada")?;
    // Sembunyikan panel lain, tampilkan yang dipilih.
    for other in AGENTS {
        if other != agent {
            if let Some(wv) = app.get_webview(&format!("panel-{other}")) {
                let _ = wv.hide();
            }
        }
    }
    let label = format!("panel-{agent}");
    if let Some(wv) = app.get_webview(&label) {
        wv.show().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let size = window.inner_size().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let width = size.width as f64 / scale;
    let height = size.height as f64 / scale;
    let panel_w = 420.0_f64.min(width * 0.45);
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
            tauri::webview::WebviewBuilder::new(&label, tauri::WebviewUrl::External(url))
                .data_directory(data_dir)
                .auto_resize(),
            LogicalPosition::new(width - panel_w, 0.0),
            LogicalSize::new(panel_w, height),
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
async fn close_panels(app: tauri::AppHandle) -> Result<(), String> {
    for agent in AGENTS {
        if let Some(wv) = app.get_webview(&format!("panel-{agent}")) {
            let _ = wv.hide();
        }
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![open_panel, close_panels])
        .run(tauri::generate_context!())
        .expect("gagal menjalankan Ruang Noir");
}
