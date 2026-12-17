//! Jembatan bangun realtime untuk sesi Muse di panel Tauri.
//!
//! Mengadaptasi pola injeksi DOM (`send.js` + `submit.js`) dari `muse-workspace`
//! agar pesan/tugas baru dari Hub WebSocket bisa langsung membangunkan agent
//! tanpa menunggu cron watcher 1 menit.
//!
//! Aturan keamanan:
//! - Tidak pernah mengklik kartu permission/Approve bawaan Muse.
//! - Menerapkan cooldown per agent agar burst pesan tidak memicu spam.
//! - String prompt selalu di-escape dengan `serde_json::to_string`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, State};

const SEND_SCRIPT: &str = include_str!("scripts/send.js");
const SUBMIT_SCRIPT: &str = include_str!("scripts/submit.js");
const PROBE_SCRIPT: &str = include_str!("scripts/probe.js");
const QUOTA_SCRIPT: &str = include_str!("scripts/quota.js");
const TASKS_SCRIPT: &str = include_str!("scripts/tasks.js");

/// Jeda minimum antar wake-up ke agent yang sama.
const WAKE_COOLDOWN: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct WakeCooldown {
    last_sent: Mutex<HashMap<String, Instant>>,
}

impl WakeCooldown {
    /// Kembalikan `Ok(())` bila agent boleh dibangunkan sekarang dan catat waktunya.
    pub fn check_and_mark(&self, agent: &str) -> Result<(), u64> {
        let mut map = self.last_sent.lock().unwrap();
        let now = Instant::now();
        if let Some(prev) = map.get(agent) {
            let elapsed = now.saturating_duration_since(*prev);
            if elapsed < WAKE_COOLDOWN {
                let remaining = (WAKE_COOLDOWN - elapsed).as_secs().max(1);
                return Err(remaining);
            }
        }
        map.insert(agent.to_string(), now);
        Ok(())
    }
}


/// Prefiks pesan satu arah dari panel Muse eksternal ke Rust lewat perubahan
/// `document.title` (tanpa membuka izin IPC Tauri ke origin eksternal).
pub const BRIDGE_PREFIX: &str = "__RN_BRIDGE__:";

pub fn parse_bridge_title(agent: &str, title: &str) -> Option<serde_json::Value> {
    let raw = title.strip_prefix(BRIDGE_PREFIX)?;
    let mut val: serde_json::Value = serde_json::from_str(raw).ok()?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert("agent".to_string(), serde_json::Value::String(agent.to_string()));
    }
    Some(val)
}

pub fn wrap_for_bridge(kind: &str, script: &str) -> String {
    let kind_json = serde_json::to_string(kind).unwrap_or_else(|_| r#""unknown""#.into());
    let expr = script.trim().trim_end_matches(';');
    format!(
        r#"(() => {{
  try {{
    const __raw = ({expr});
    const __data = typeof __raw === "string" ? JSON.parse(__raw) : __raw;
    const __prev = document.title;
    document.title = "{BRIDGE_PREFIX}" + JSON.stringify({{ kind: {kind_json}, data: __data }});
    setTimeout(() => {{ if (document.title.startsWith("{BRIDGE_PREFIX}")) document.title = __prev; }}, 50);
  }} catch (__e) {{
    const __prev = document.title;
    document.title = "{BRIDGE_PREFIX}" + JSON.stringify({{ kind: {kind_json}, data: {{ ok: false, error: String(__e) }} }});
    setTimeout(() => {{ if (document.title.startsWith("{BRIDGE_PREFIX}")) document.title = __prev; }}, 50);
  }}
}})()"#
    )
}

pub fn build_send_script(text: &str, append: bool) -> Result<String, String> {
    let encoded = serde_json::to_string(text).map_err(|e| e.to_string())?;
    Ok(SEND_SCRIPT
        .replace("__TEXT__", &encoded)
        .replace("__APPEND__", if append { "true" } else { "false" }))
}

/// Bangunkan sesi Muse milik `agent` dengan menyuntikkan prompt singkat.
///
/// Jika panel agent belum terbuka dan `auto_open == false`, command ini
/// mengembalikan error agar app tidak memaksa membuka webview berat di luar
/// kendali pengguna.
#[tauri::command]
pub async fn wake_agent(
    app: AppHandle,
    cooldown: State<'_, WakeCooldown>,
    agent: String,
    text: String,
    auto_open: Option<bool>,
    append: Option<bool>,
) -> Result<String, String> {
    if !crate::AGENTS.contains(&agent.as_str()) {
        return Err("agent tidak dikenal".into());
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("teks wake-up kosong".into());
    }
    if let Err(wait_secs) = cooldown.check_and_mark(&agent) {
        return Ok(format!("cooldown:{wait_secs}s"));
    }

    let label = format!("panel-{agent}");
    if app.get_webview(&label).is_none() {
        if auto_open.unwrap_or(false) {
            crate::open_panel_inner(app.clone(), agent.clone()).await?;
            // Beri waktu singkat agar webview mulai memuat halaman Muse.
            tokio::time::sleep(Duration::from_millis(1200)).await;
        } else {
            return Err("panel agent belum terbuka".into());
        }
    }

    let wv = app
        .get_webview(&label)
        .ok_or_else(|| "panel agent tidak tersedia".to_string())?;

    let send_js = build_send_script(trimmed, append.unwrap_or(false))?;
    wv.eval(&send_js).map_err(|e| e.to_string())?;
    tokio::time::sleep(Duration::from_millis(180)).await;
    wv.eval(SUBMIT_SCRIPT).map_err(|e| e.to_string())?;

    Ok("woken".into())
}

/// Jalankan probe status ringan (`loggedIn`, `working`, `needsApproval`) pada panel aktif.
/// Hasil tidak diklik otomatis; dikembalikan sebagai eksekusi eval sisi webview.
#[tauri::command]
pub async fn probe_panel(app: AppHandle, agent: String) -> Result<(), String> {
    if !crate::AGENTS.contains(&agent.as_str()) {
        return Err("agent tidak dikenal".into());
    }
    let wv = app
        .get_webview(&format!("panel-{agent}"))
        .ok_or_else(|| "panel belum terbuka".to_string())?;
    wv.eval(&wrap_for_bridge("probe", PROBE_SCRIPT)).map_err(|e| e.to_string())
}

/// Jalankan pemeriksaan kuota (`fetchSubscriptionAction`) pada panel agent aktif.
#[tauri::command]
pub async fn check_quota(app: AppHandle, agent: String) -> Result<(), String> {
    if !crate::AGENTS.contains(&agent.as_str()) {
        return Err("agent tidak dikenal".into());
    }
    let wv = app
        .get_webview(&format!("panel-{agent}"))
        .ok_or_else(|| "panel belum terbuka".to_string())?;
    wv.eval(&wrap_for_bridge("quota", QUOTA_SCRIPT)).map_err(|e| e.to_string())
}

/// Jalankan pembacaan daftar tugas terjadwal (cron/watcher) pada panel agent aktif.
#[tauri::command]
pub async fn check_tasks(app: AppHandle, agent: String) -> Result<(), String> {
    if !crate::AGENTS.contains(&agent.as_str()) {
        return Err("agent tidak dikenal".into());
    }
    let wv = app
        .get_webview(&format!("panel-{agent}"))
        .ok_or_else(|| "panel belum terbuka".to_string())?;
    wv.eval(&wrap_for_bridge("tasks", TASKS_SCRIPT)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_send_script_escapes_quotes_and_newlines() {
        let js = build_send_script("cek hub \"baru\"\nbaris 2", false).unwrap();
        assert!(js.contains(r#""cek hub \"baru\"\nbaris 2""#));
        assert!(js.contains("const append = false;"));
        assert!(!js.contains("__TEXT__"));
        assert!(!js.contains("__APPEND__"));
    }


    #[test]
    fn parse_bridge_title_extracts_payload_and_ignores_normal_titles() {
        assert!(parse_bridge_title("rakit", "Muse").is_none());
        let parsed = parse_bridge_title("rakit", r#"__RN_BRIDGE__:{"kind":"probe","data":{"loggedIn":true}}"#).unwrap();
        assert_eq!(parsed["agent"], "rakit");
        assert_eq!(parsed["kind"], "probe");
        assert_eq!(parsed["data"]["loggedIn"], true);
    }

    #[test]
    fn wrap_for_bridge_embeds_kind_and_prefix() {
        let wrapped = wrap_for_bridge("quota", "() => '{}'");
        assert!(wrapped.contains(BRIDGE_PREFIX));
        assert!(wrapped.contains(r#""quota""#));
    }

    #[test]
    fn cooldown_blocks_immediate_duplicate_wake() {
        let cd = WakeCooldown::default();
        assert!(cd.check_and_mark("rakit").is_ok());
        assert!(cd.check_and_mark("rakit").is_err());
        assert!(cd.check_and_mark("kulik").is_ok());
    }
}
