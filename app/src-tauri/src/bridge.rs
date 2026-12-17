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
    wv.eval(PROBE_SCRIPT).map_err(|e| e.to_string())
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
    wv.eval(QUOTA_SCRIPT).map_err(|e| e.to_string())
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
    wv.eval(TASKS_SCRIPT).map_err(|e| e.to_string())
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
    fn cooldown_blocks_immediate_duplicate_wake() {
        let cd = WakeCooldown::default();
        assert!(cd.check_and_mark("rakit").is_ok());
        assert!(cd.check_and_mark("rakit").is_err());
        assert!(cd.check_and_mark("kulik").is_ok());
    }
}
