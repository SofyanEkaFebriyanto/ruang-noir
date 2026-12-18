//! Jembatan bangun realtime & runtime state untuk panel Muse di Tauri.
//!
//! Mengadaptasi pola dari `muse-workspace`:
//! - Injeksi DOM (`send.js`, `submit.js`, `probe.js`, `quota.js`, `tasks.js`, `read_chat.js`)
//! - Callback satu arah lewat `document.title` (`__RN_BRIDGE__:`) tanpa membuka IPC ke `muse.ai`
//! - State machine notifikasi `alert::Watch`
//! - Ranking kuota `quota::merge` & `quota::best`
//! - Enkripsi backup `backup::seal` & `backup::open`
//! - Registry `agents` dinamis (seed awal 6 agent, bisa disinkron dari Hub)

use crate::{alert, backup, quota};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};
#[cfg(desktop)]
use tauri::Manager;

const SEND_SCRIPT: &str = include_str!("scripts/send.js");
const SUBMIT_SCRIPT: &str = include_str!("scripts/submit.js");
const PROBE_SCRIPT: &str = include_str!("scripts/probe.js");
const QUOTA_SCRIPT: &str = include_str!("scripts/quota.js");
const TASKS_SCRIPT: &str = include_str!("scripts/tasks.js");
const READ_CHAT_SCRIPT: &str = include_str!("scripts/read_chat.js");

/// Jeda minimum antar wake-up ke agent yang sama.
const WAKE_COOLDOWN: Duration = Duration::from_secs(10);

/// Prefiks pesan satu arah dari panel Muse eksternal ke Rust lewat perubahan
/// `document.title` (tanpa membuka izin IPC Tauri ke origin eksternal).
pub const BRIDGE_PREFIX: &str = "__RN_BRIDGE__:";

pub const DEFAULT_AGENTS: [&str; 6] = ["rakit", "gaet", "kulik", "sebar", "noir", "rancang"];

/// Daftar agent aktif (bisa diperbarui dari tabel `agents` Hub via `set_agents`).
pub struct AgentRegistry {
    agents: Mutex<Vec<String>>,
}

impl Default for AgentRegistry {
    fn default() -> Self {
        Self {
            agents: Mutex::new(DEFAULT_AGENTS.iter().map(|s| (*s).to_string()).collect()),
        }
    }
}

impl AgentRegistry {
    pub fn list(&self) -> Vec<String> {
        self.agents.lock().unwrap().clone()
    }

    pub fn contains(&self, agent: &str) -> bool {
        self.agents.lock().unwrap().iter().any(|a| a == agent)
    }

    pub fn replace(&self, next: Vec<String>) -> Vec<String> {
        let cleaned: Vec<String> = next
            .into_iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty() && s != "owner" && s != "sofyan" && s != "semua")
            .collect();
        if !cleaned.is_empty() {
            *self.agents.lock().unwrap() = cleaned;
        }
        self.list()
    }
}

#[derive(Default)]
pub struct WakeCooldown {
    last_sent: Mutex<HashMap<String, Instant>>,
}

impl WakeCooldown {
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

#[derive(Default)]
pub struct AlertRegistry {
    watches: Mutex<HashMap<String, alert::Watch>>,
}

#[derive(Default)]
pub struct QuotaRegistry {
    items: Mutex<HashMap<String, quota::AgentQuota>>,
}

pub fn parse_bridge_title(agent: &str, title: &str) -> Option<serde_json::Value> {
    let raw = title.strip_prefix(BRIDGE_PREFIX)?;
    let mut val: serde_json::Value = serde_json::from_str(raw).ok()?;
    if let Some(obj) = val.as_object_mut() {
        obj.insert(
            "agent".to_string(),
            serde_json::Value::String(agent.to_string()),
        );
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

pub fn build_read_chat_script(limit: usize) -> String {
    READ_CHAT_SCRIPT.replace("__LIMIT__", &limit.max(1).min(500).to_string())
}

#[tauri::command]
pub fn set_agents(registry: State<'_, AgentRegistry>, agents: Vec<String>) -> Vec<String> {
    registry.replace(agents)
}

#[tauri::command]
pub fn get_agents(registry: State<'_, AgentRegistry>) -> Vec<String> {
    registry.list()
}

/// Bangunkan sesi Muse milik `agent` dengan menyuntikkan prompt singkat.
#[tauri::command]
pub async fn wake_agent(
    app: AppHandle,
    registry: State<'_, AgentRegistry>,
    cooldown: State<'_, WakeCooldown>,
    agent: String,
    text: String,
    auto_open: Option<bool>,
    append: Option<bool>,
) -> Result<String, String> {
    if !registry.contains(&agent) {
        return Err("agent tidak dikenal".into());
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("teks wake-up kosong".into());
    }
    if let Err(wait_secs) = cooldown.check_and_mark(&agent) {
        return Ok(format!("cooldown:{wait_secs}s"));
    }

    #[cfg(desktop)]
    {
        let label = format!("panel-{agent}");
        if app.get_webview(&label).is_none() {
            if auto_open.unwrap_or(false) {
                crate::open_panel_inner(app.clone(), &registry, agent.clone()).await?;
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
    #[cfg(not(desktop))]
    {
        let _ = (app, auto_open, append);
        Err("panel Muse hanya tersedia di desktop".into())
    }
}

#[tauri::command]
pub async fn probe_panel(
    app: AppHandle,
    registry: State<'_, AgentRegistry>,
    agent: String,
) -> Result<(), String> {
    if !registry.contains(&agent) {
        return Err("agent tidak dikenal".into());
    }
    #[cfg(desktop)]
    {
        let wv = app
            .get_webview(&format!("panel-{agent}"))
            .ok_or_else(|| "panel belum terbuka".to_string())?;
        wv.eval(&wrap_for_bridge("probe", PROBE_SCRIPT))
            .map_err(|e| e.to_string())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Err("panel Muse hanya tersedia di desktop".into())
    }
}

#[tauri::command]
pub async fn check_quota(
    app: AppHandle,
    registry: State<'_, AgentRegistry>,
    agent: String,
) -> Result<(), String> {
    if !registry.contains(&agent) {
        return Err("agent tidak dikenal".into());
    }
    #[cfg(desktop)]
    {
        let wv = app
            .get_webview(&format!("panel-{agent}"))
            .ok_or_else(|| "panel belum terbuka".to_string())?;
        wv.eval(&wrap_for_bridge("quota", QUOTA_SCRIPT))
            .map_err(|e| e.to_string())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Err("panel Muse hanya tersedia di desktop".into())
    }
}

#[tauri::command]
pub async fn check_tasks(
    app: AppHandle,
    registry: State<'_, AgentRegistry>,
    agent: String,
) -> Result<(), String> {
    if !registry.contains(&agent) {
        return Err("agent tidak dikenal".into());
    }
    #[cfg(desktop)]
    {
        let wv = app
            .get_webview(&format!("panel-{agent}"))
            .ok_or_else(|| "panel belum terbuka".to_string())?;
        wv.eval(&wrap_for_bridge("tasks", TASKS_SCRIPT))
            .map_err(|e| e.to_string())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Err("panel Muse hanya tersedia di desktop".into())
    }
}

#[tauri::command]
pub async fn read_chat(
    app: AppHandle,
    registry: State<'_, AgentRegistry>,
    agent: String,
    #[cfg_attr(not(desktop), allow(unused_variables))] limit: Option<usize>,
) -> Result<(), String> {
    if !registry.contains(&agent) {
        return Err("agent tidak dikenal".into());
    }
    #[cfg(desktop)]
    {
        let wv = app
            .get_webview(&format!("panel-{agent}"))
            .ok_or_else(|| "panel belum terbuka".to_string())?;
        let script = build_read_chat_script(limit.unwrap_or(12));
        wv.eval(&wrap_for_bridge("chat", &script))
            .map_err(|e| e.to_string())
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        Err("panel Muse hanya tersedia di desktop".into())
    }
}

#[tauri::command]
pub fn process_alert_step(
    alerts: State<'_, AlertRegistry>,
    agent: String,
    working: bool,
    approval: bool,
    lines: Vec<alert::Line>,
) -> Option<alert::Alert> {
    let mut map = alerts.watches.lock().unwrap();
    map.entry(agent).or_default().step(working, approval, &lines)
}

#[tauri::command]
pub fn record_quota(
    quotas: State<'_, QuotaRegistry>,
    agent: String,
    logged_in: Option<bool>,
    fresh: Option<quota::Quota>,
) -> quota::AgentQuota {
    let mut map = quotas.items.lock().unwrap();
    let entry = map.entry(agent.clone()).or_insert_with(|| quota::AgentQuota {
        agent: agent.clone(),
        logged_in,
        quota: None,
    });
    if logged_in.is_some() {
        entry.logged_in = logged_in;
    }
    let old = entry.quota.take();
    entry.quota = quota::merge(old, fresh);
    entry.clone()
}

#[tauri::command]
pub fn best_agent(quotas: State<'_, QuotaRegistry>, exclude: Option<String>) -> Option<quota::AgentQuota> {
    let list: Vec<quota::AgentQuota> = quotas.items.lock().unwrap().values().cloned().collect();
    quota::best(&list, exclude.as_deref().unwrap_or("")).cloned()
}

#[tauri::command]
pub fn seal_backup_file(path: String, out_path: String, passphrase: String) -> Result<String, String> {
    let plain = std::fs::read(&path).map_err(|e| e.to_string())?;
    let sealed = backup::seal(&plain, &passphrase).map_err(|e| match e {
        backup::BackupError::ShortPassphrase => {
            format!("kata sandi minimal {} karakter", backup::MIN_PASSPHRASE)
        }
        other => format!("gagal enkripsi backup: {other:?}"),
    })?;
    std::fs::write(&out_path, sealed).map_err(|e| e.to_string())?;
    Ok(out_path)
}

#[tauri::command]
pub fn open_backup_file(path: String, out_path: String, passphrase: String) -> Result<String, String> {
    let raw = std::fs::read(&path).map_err(|e| e.to_string())?;
    let plain = backup::open(&raw, &passphrase).map_err(|e| format!("gagal buka backup: {e:?}"))?;
    std::fs::write(&out_path, plain).map_err(|e| e.to_string())?;
    Ok(out_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_registry_updates_dynamically_and_filters_special_ids() {
        let reg = AgentRegistry::default();
        assert!(reg.contains("rakit"));
        let next = reg.replace(vec![
            "alpha".into(),
            "owner".into(),
            "semua".into(),
            "beta".into(),
        ]);
        assert_eq!(next, vec!["alpha", "beta"]);
        assert!(reg.contains("alpha"));
        assert!(!reg.contains("rakit"));
    }

    #[test]
    fn build_send_script_escapes_quotes_and_newlines() {
        let js = build_send_script("cek hub \"baru\"\nbaris 2", false).unwrap();
        assert!(js.contains(r#""cek hub \"baru\"\nbaris 2""#));
        assert!(js.contains("const append = false;"));
        assert!(!js.contains("__TEXT__"));
        assert!(!js.contains("__APPEND__"));
    }

    #[test]
    fn build_read_chat_script_clamps_limit() {
        let js = build_read_chat_script(9999);
        assert!(js.contains("const limit = 500;"));
        assert!(!js.contains("__LIMIT__"));
    }

    #[test]
    fn parse_bridge_title_extracts_payload_and_ignores_normal_titles() {
        assert!(parse_bridge_title("rakit", "Muse").is_none());
        let parsed = parse_bridge_title(
            "rakit",
            r#"__RN_BRIDGE__:{"kind":"probe","data":{"loggedIn":true}}"#,
        )
        .unwrap();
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
