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

/// Sanitasi id agent sebelum dipakai sebagai label webview dan nama folder
/// profile. Hanya huruf kecil, angka, `-`, `_`, diawali alfanumerik, maks 32
/// karakter. Id khusus hub (`owner`, `sofyan`, `semua`, `all`) ditolak supaya
/// tidak pernah jadi panel. Ini menutup path traversal lewat id seperti
/// `../lain` yang sebelumnya lolos ke `profiles/<agent>`.
pub fn sanitize_agent_id(raw: &str) -> Option<String> {
    let id = raw.trim().to_lowercase();
    if id.is_empty() || id.len() > 32 {
        return None;
    }
    if matches!(id.as_str(), "owner" | "sofyan" | "semua" | "all") {
        return None;
    }
    let mut chars = id.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    Some(id)
}

impl AgentRegistry {
    pub fn list(&self) -> Vec<String> {
        self.agents.lock().unwrap().clone()
    }

    pub fn contains(&self, agent: &str) -> bool {
        self.agents.lock().unwrap().iter().any(|a| a == agent)
    }

    pub fn replace(&self, next: Vec<String>) -> Vec<String> {
        let mut cleaned: Vec<String> = Vec::new();
        for raw in next {
            if let Some(id) = sanitize_agent_id(&raw) {
                if !cleaned.contains(&id) {
                    cleaned.push(id);
                }
            }
            if cleaned.len() >= 32 {
                break;
            }
        }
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
    /// Cek tanpa menandai. Penandaan hanya sesudah wake benar-benar
    /// terkirim ke panel, supaya kegagalan (panel tertutup, draft pengguna)
    /// tidak ikut menghabiskan jatah cooldown.
    pub fn check(&self, agent: &str) -> Result<(), u64> {
        let map = self.last_sent.lock().unwrap();
        if let Some(prev) = map.get(agent) {
            let elapsed = Instant::now().saturating_duration_since(*prev);
            if elapsed < WAKE_COOLDOWN {
                let remaining = (WAKE_COOLDOWN - elapsed).as_secs().max(1);
                return Err(remaining);
            }
        }
        Ok(())
    }

    pub fn mark(&self, agent: &str) {
        self.last_sent
            .lock()
            .unwrap()
            .insert(agent.to_string(), Instant::now());
    }

    pub fn check_and_mark(&self, agent: &str) -> Result<(), u64> {
        self.check(agent)?;
        self.mark(agent);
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

/// Jenis callback yang sah dari panel. Di luar daftar ini ditolak, supaya
/// halaman panel tidak bisa memalsukan event bridge jenis lain lewat title.
pub const BRIDGE_KINDS: [&str; 5] = ["probe", "quota", "tasks", "chat", "wake"];

/// Batas ukuran payload title. Hasil baca chat 500 pesan pun jauh di bawah ini.
pub const BRIDGE_MAX_BYTES: usize = 256 * 1024;

pub fn parse_bridge_title(agent: &str, title: &str) -> Option<serde_json::Value> {
    if title.len() > BRIDGE_MAX_BYTES {
        return None;
    }
    let raw = title.strip_prefix(BRIDGE_PREFIX)?;
    let mut val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let obj = val.as_object_mut()?;
    let kind = obj.get("kind")?.as_str()?;
    if !BRIDGE_KINDS.contains(&kind) {
        return None;
    }
    if !obj.get("data").map(|d| d.is_object()).unwrap_or(false) {
        return None;
    }
    // Agent selalu dari closure panel yang sah, bukan dari isi payload.
    obj.insert(
        "agent".to_string(),
        serde_json::Value::String(agent.to_string()),
    );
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

/// Satu script wake: isi kotak pesan, lalu hanya tekan kirim bila pengisian
/// berhasil. Hasil tiap tahap dilaporkan balik lewat title bridge kind
/// `wake`, jadi UI bisa membedakan berhasil dan gagal. Tanpa ini, draft
/// pengguna yang menahan pengisian bisa ikut terkirim oleh submit buta.
pub fn build_wake_script(text: &str, append: bool) -> Result<String, String> {
    let send = build_send_script(text, append)?;
    let send_expr = send.trim().trim_end_matches(';');
    let submit_expr = SUBMIT_SCRIPT.trim().trim_end_matches(';');
    Ok(format!(
        r#"(() => {{
  const __report = (__data) => {{
    const __prev = document.title;
    document.title = "{BRIDGE_PREFIX}" + JSON.stringify({{ kind: "wake", data: __data }});
    setTimeout(() => {{ if (document.title.startsWith("{BRIDGE_PREFIX}")) document.title = __prev; }}, 50);
  }};
  try {{
    const __sent = JSON.parse(({send_expr}));
    if (!__sent.ok) {{
      __report({{ ok: false, stage: "send", error: __sent.error || "gagal mengisi kotak pesan" }});
      return;
    }}
    setTimeout(() => {{
      try {{
        const __sub = JSON.parse(({submit_expr}));
        if (__sub.ok) __report({{ ok: true, stage: "submit" }});
        else __report({{ ok: false, stage: "submit", error: __sub.error || "gagal menekan tombol kirim" }});
      }} catch (__e) {{
        __report({{ ok: false, stage: "submit", error: String(__e) }});
      }}
    }}, 180);
  }} catch (__e) {{
    __report({{ ok: false, stage: "send", error: String(__e) }});
  }}
}})()"#
    ))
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
    if trimmed.chars().count() > 4000 {
        return Err("teks wake-up terlalu panjang".into());
    }
    if let Err(wait_secs) = cooldown.check(&agent) {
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

        // Hasil send/submit dilaporkan panel lewat event rn-bridge kind wake.
        let wake_js = build_wake_script(trimmed, append.unwrap_or(false))?;
        wv.eval(&wake_js).map_err(|e| e.to_string())?;
        cooldown.mark(&agent);

        Ok("dispatched".into())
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
    registry: State<'_, AgentRegistry>,
    alerts: State<'_, AlertRegistry>,
    agent: String,
    working: bool,
    approval: bool,
    lines: Vec<alert::Line>,
) -> Result<Option<alert::Alert>, String> {
    if !registry.contains(&agent) {
        return Err("agent tidak dikenal".into());
    }
    let mut map = alerts.watches.lock().unwrap();
    Ok(map.entry(agent).or_default().step(working, approval, &lines))
}

#[tauri::command]
pub fn record_quota(
    registry: State<'_, AgentRegistry>,
    quotas: State<'_, QuotaRegistry>,
    agent: String,
    logged_in: Option<bool>,
    fresh: Option<quota::Quota>,
) -> Result<quota::AgentQuota, String> {
    if !registry.contains(&agent) {
        return Err("agent tidak dikenal".into());
    }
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
    Ok(entry.clone())
}

#[tauri::command]
pub fn best_agent(quotas: State<'_, QuotaRegistry>, exclude: Option<String>) -> Option<quota::AgentQuota> {
    let list: Vec<quota::AgentQuota> = quotas.items.lock().unwrap().values().cloned().collect();
    quota::best(&list, exclude.as_deref().unwrap_or("")).cloned()
}

/// Path backup hanya nama berkas polos di folder kerja app, tanpa pemisah
/// folder atau `..`, dengan ekstensi yang diharapkan. Menutup baca/tulis
/// berkas sembarang lewat invoke dari UI.
pub fn safe_backup_name(raw: &str, ext: &str) -> Result<String, String> {
    let name = raw.trim();
    let ok = !name.is_empty()
        && name.len() <= 128
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && name.ends_with(ext)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if ok {
        Ok(name.to_string())
    } else {
        Err(format!("nama berkas backup harus polos dan berakhiran {ext}"))
    }
}

#[tauri::command]
pub fn seal_backup_file(path: String, out_path: String, passphrase: String) -> Result<String, String> {
    let path = safe_backup_name(&path, ".json")?;
    let out_path = safe_backup_name(&out_path, ".rnb1")?;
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
    let path = safe_backup_name(&path, ".rnb1")?;
    let out_path = safe_backup_name(&out_path, ".json")?;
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

    #[test]
    fn cooldown_check_does_not_consume_slot() {
        let cd = WakeCooldown::default();
        assert!(cd.check("rakit").is_ok());
        assert!(cd.check("rakit").is_ok());
        cd.mark("rakit");
        assert!(cd.check("rakit").is_err());
        assert!(cd.check("kulik").is_ok());
    }

    #[test]
    fn sanitize_agent_id_blocks_traversal_and_special_ids() {
        assert_eq!(sanitize_agent_id(" Rakit "), Some("rakit".into()));
        assert_eq!(sanitize_agent_id("agent-2_a"), Some("agent-2_a".into()));
        for bad in ["../lain", "a/b", "a\\b", ".hidden", "-rakit", "", "owner", "semua", "all", "sofyan", "a b", "a.b"] {
            assert_eq!(sanitize_agent_id(bad), None, "{bad}");
        }
        assert_eq!(sanitize_agent_id(&"a".repeat(33)), None);
    }

    #[test]
    fn registry_replace_sanitizes_and_dedupes() {
        let reg = AgentRegistry::default();
        let next = reg.replace(vec![
            "rakit".into(),
            "RAKIT".into(),
            "../jahat".into(),
            "kulik".into(),
        ]);
        assert_eq!(next, vec!["rakit", "kulik"]);
    }

    #[test]
    fn parse_bridge_title_rejects_forged_kind_and_payload() {
        // Jenis di luar whitelist ditolak.
        assert!(parse_bridge_title("rakit", r#"__RN_BRIDGE__:{"kind":"approve","data":{}}"#).is_none());
        // Data bukan objek ditolak.
        assert!(parse_bridge_title("rakit", r#"__RN_BRIDGE__:{"kind":"probe","data":"x"}"#).is_none());
        // Agent palsu di payload ditimpa agent panel yang sah.
        let parsed = parse_bridge_title(
            "kulik",
            r#"__RN_BRIDGE__:{"kind":"wake","agent":"rakit","data":{"ok":true}}"#,
        )
        .unwrap();
        assert_eq!(parsed["agent"], "kulik");
        // Payload raksasa ditolak.
        let big = format!(
            "__RN_BRIDGE__:{{\"kind\":\"chat\",\"data\":{{\"x\":\"{}\"}}}}",
            "a".repeat(BRIDGE_MAX_BYTES)
        );
        assert!(parse_bridge_title("rakit", &big).is_none());
    }

    #[test]
    fn build_wake_script_reports_result_and_guards_submit() {
        let js = build_wake_script("halo @rakit", false).unwrap();
        assert!(js.contains(r#""wake""#));
        assert!(js.contains("stage: \"send\""));
        assert!(js.contains("stage: \"submit\""));
        assert!(js.contains("if (!__sent.ok)"));
        assert!(!js.contains("__TEXT__"));
        assert!(!js.contains("__APPEND__"));
    }

    #[test]
    fn safe_backup_name_blocks_paths() {
        assert_eq!(safe_backup_name("ruang-noir-state.json", ".json").unwrap(), "ruang-noir-state.json");
        assert!(safe_backup_name("../state.json", ".json").is_err());
        assert!(safe_backup_name("/tmp/state.json", ".json").is_err());
        assert!(safe_backup_name("state.json", ".rnb1").is_err());
        assert!(safe_backup_name("state..json", ".json").is_err());
    }
}
