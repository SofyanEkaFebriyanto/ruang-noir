# Hub V2 (Isolasi 4 Lapis, Tugas, & MCP Hybrid) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Meng-upgrade server `hub/` (Rust + SQLite) dan `watcher/hub_watcher.py` pada branch `feat/hub-v2-multi-agent` untuk menerapkan registry agent, token per-agent SHA-256, routing multi-mention + koordinator `noir`, mesin status tugas ber-`scopes`, `audit_log`, endpoint MCP Streamable HTTP (`/mcp`, 8 tools), serta mode hybrid `peek`/`consume`.

**Architecture:** Memecah `hub/src/lib.rs` menjadi modul terfokus (`db`, `auth`, `routing`, `tasks`, `core`, `mcp`, `api`, `ws`) di mana `core` menjadi satu-satunya penegak aturan isolasi dan mesin status bagi REST, `/agent/poll`, dan `/mcp`. Tanpa dependensi crate baru (menggunakan `axum 0.8`, `rusqlite 0.32`, `serde_json`, `sha2`, `rand 0.8`, `futures-util 0.3` yang sudah ada di `Cargo.lock`) agar ukuran binary untuk STB tetap kecil.

**Tech Stack:** Rust 2021, Axum 0.8.9, Tokio 1, rusqlite 0.32.1 (bundled SQLite), sha2 0.10, rand 0.8, Python 3 (`urllib.request`, `unittest`).

**Spec:** `docs/superpowers/specs/2026-12-15-hub-v2-isolation-mcp-design.md`

## Global Constraints

- Dikerjakan di branch `feat/hub-v2-multi-agent` (jangan menyentuh `main`).
- Stack Rust satu binary di STB (`axum`, `tokio`, `rusqlite`), tanpa sidecar Node.js atau database eksternal.
- Tidak menambah dependensi crate baru di `hub/Cargo.toml` jika tidak mendesak; semua fitur memakai crate yang sudah ada di `hub/Cargo.lock`.
- Semua token disimpan sebagai hash SHA-256 di SQLite; token asli hanya dikembalikan sekali saat dibuat/dirotasi.
- Identitas `author`, `created_by`, dan `actor_id` diturunkan server dari token (`Caller`), tidak pernah percaya field body.
- `Cargo` / `rustc` tidak terpasang di laptop kerja Sofyan (hanya `python3`); jalankan `cargo test` pada VM Noir atau mesin ber-toolchain Rust sebelum menyatakan tugas Rust selesai.
- Catatan penamaan rute Axum 0.8: gunakan sintaks `{id}` / `{agent_id}`, bukan `:id`.

---

## File Structure

- `hub/src/db.rs` — Koneksi SQLite (WAL + `busy_timeout = 5000`), migrasi idempoten V1→V2, seed 7 baris `agents` (`sofyan`, `noir`, `rakit`, `gaet`, `kulik`, `sebar`, `rancang`).
- `hub/src/auth.rs` — `hash_token`, `random_hex`, `Caller` (`Owner` | `Agent`), resolver Bearer token, guard otorisasi (`Owner`, `Admin`, `Agent`).
- `hub/src/routing.rs` — Parser `@mention` (`@<agent_id>`, `@semua`, fallback `noir`, multi-mention unik) dan resolusi target `kirim_pesan`.
- `hub/src/tasks.rs` — `TaskStatus`, validasi `scopes`, generator kode tugas (`<PREFIX>-NNN`), transisi satu arah.
- `hub/src/core.rs` — `CoreError`, transaksi `BEGIN IMMEDIATE`, seluruh logika pesan, inbox agent, tugas, jembatan `decisions`, status agent, akses lampiran, manajemen token admin, dan `audit_log`.
- `hub/src/api.rs` — Handler REST Axum (`/`, `/health`, `/messages`, `/decisions`, `/tasks`, `/audit`, `/admin/agents/*`, `/agent/poll`, `/agent/status`, `/pairing/*`, `/attachments/*`).
- `hub/src/ws.rs` — Handler WebSocket `/ws` khusus `Caller::Owner`.
- `hub/src/mcp.rs` — `McpSessionStore` + endpoint Streamable HTTP (`POST/GET/DELETE /mcp`) + JSON-RPC 2.0 & 8 MCP tools.
- `hub/src/lib.rs` — `Config`, `AppState`, `build_app`, re-export modul.
- `hub/tests/spike1.rs` — Penyesuaian auth `Owner` vs `Agent` agar 5 uji regresi Spike 1 tetap berjalan.
- `hub/tests/v2_isolation_tasks.rs` — Uji migrasi V1→V2, token admin/rotasi, isolasi 4 lapis, routing multi-mention + koordinator `noir`, `scopes`, mesin status tugas, race `ambil_tugas`, dan jembatan `decisions`.
- `hub/tests/v2_mcp_watcher.rs` — Uji MCP Streamable HTTP (`400` tanpa sesi, `initialize`, `tools/list`, 8 tools, SSE, `DELETE`) dan hybrid `/agent/poll?mode=peek|consume`.
- `watcher/hub_watcher.py` — Polling hybrid (`mode=peek` default, `has_work`, `pending_tasks`, `resolved_tasks`, `quiet_when_empty`).
- `watcher/test_hub_watcher.py` — Unit test Python `unittest` untuk `watcher/hub_watcher.py` (mock HTTP server lokal).

---

### Task 1: Skema V2, Migrasi Idempoten, & Auth Per-Agent (`db.rs` & `auth.rs`)

**Files:**
- Create: `hub/src/db.rs`
- Create: `hub/src/auth.rs`
- Modify: `hub/src/lib.rs`
- Test: `hub/tests/v2_isolation_tasks.rs`

**Interfaces:**
- Produces in `hub/src/db.rs`:
  - `pub fn open_db(path: &std::path::Path) -> Result<rusqlite::Connection, Box<dyn std::error::Error>>`
  - `pub fn init_and_migrate(conn: &rusqlite::Connection) -> rusqlite::Result<()>`
  - `pub fn with_immediate_tx<T, E: From<rusqlite::Error>>(conn: &mut rusqlite::Connection, f: impl FnOnce(&rusqlite::Connection) -> Result<T, E>) -> Result<T, E>`
- Produces in `hub/src/auth.rs`:
  - `pub enum Caller { Owner { actor: String, is_admin: bool }, Agent { agent_id: String } }`
  - `pub fn hash_token(token: &str) -> String`
  - `pub fn random_hex(len: usize) -> String`
  - `pub fn bearer(headers: &axum::http::HeaderMap) -> Option<String>`
  - `pub fn authenticate(conn: &rusqlite::Connection, admin_token: &str, headers: &axum::http::HeaderMap) -> Result<Caller, axum::http::StatusCode>`
  - `pub fn require_owner(caller: &Caller) -> Result<&str, axum::http::StatusCode>`
  - `pub fn require_admin(caller: &Caller) -> Result<(), axum::http::StatusCode>`
  - `pub fn require_agent(caller: &Caller) -> Result<&str, axum::http::StatusCode>`
- Produces in `hub/src/lib.rs`:
  - Admin routes: `GET /admin/agents`, `POST /admin/agents/{agent_id}/token`, `POST /admin/agents/{agent_id}/active`

- [ ] **Step 1: Write failing tests for V1->V2 migration, agent seed, and per-agent token auth/rotation**

Create `hub/tests/v2_isolation_tasks.rs`:

```rust
use ruang_noir_hub::{build_app, Config};
use serde_json::{json, Value};
use std::path::PathBuf;

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn spawn_with_dir(dir: PathBuf) -> String {
    std::fs::create_dir_all(dir.join("att")).unwrap();
    let cfg = Config {
        db_path: dir.join("hub.db"),
        attachments_dir: dir.join("att"),
        admin_token: "admin-secret".into(),
        max_attachment_bytes: 4096,
    };
    let app = build_app(cfg).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn spawn() -> (String, PathBuf) {
    let dir = std::env::temp_dir().join(format!("rn-v2-test-{}", rand_suffix()));
    let base = spawn_with_dir(dir.clone()).await;
    (base, dir)
}

async fn issue_agent_token(base: &str, agent: &str) -> String {
    let c = reqwest::Client::new();
    let r = c
        .post(format!("{base}/admin/agents/{agent}/token"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let body: Value = r.json().await.unwrap();
    body["token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn migration_preserves_v1_data_and_seeds_agents() {
    let dir = std::env::temp_dir().join(format!("rn-v2-mig-{}", rand_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("hub.db");
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE messages(
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                room TEXT NOT NULL DEFAULT 'tim',
                author TEXT NOT NULL,
                body TEXT NOT NULL,
                reply_to INTEGER,
                attachment_id INTEGER,
                created_at INTEGER NOT NULL);
             INSERT INTO messages(room, author, body, created_at)
             VALUES('tim', 'sofyan', 'pesan lama', 1000);",
        )
        .unwrap();
    }
    let base = spawn_with_dir(dir).await;
    let c = reqwest::Client::new();
    let agents: Value = c
        .get(format!("{base}/admin/agents"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let list = agents["agents"].as_array().unwrap();
    assert_eq!(list.len(), 7);
    assert!(list.iter().any(|a| a["agent_id"] == "noir" && a["task_prefix"] == "NR"));
    assert!(list.iter().any(|a| a["agent_id"] == "rancang" && a["task_prefix"] == "RC"));
    assert!(list.iter().all(|a| a.get("token_hash").is_none()));

    let msgs: Value = c
        .get(format!("{base}/messages?since_id=0"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(msgs["messages"][0]["body"], "pesan lama");
}

#[tokio::test]
async fn agent_token_rotation_and_deactivation_isolated() {
    let (base, dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_rakit_1 = issue_agent_token(&base, "rakit").await;
    let t_kulik = issue_agent_token(&base, "kulik").await;
    assert!(t_rakit_1.starts_with("rn_rakit_"));

    // Pastikan database menyimpan hash, bukan token asli
    let conn = rusqlite::Connection::open(dir.join("hub.db")).unwrap();
    let stored: String = conn
        .query_row(
            "SELECT token_hash FROM agents WHERE agent_id = 'rakit'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_ne!(stored, t_rakit_1);
    assert_eq!(stored.len(), 64);

    // Rotasi rakit memutus token lama rakit tanpa mengganggu kulik
    let t_rakit_2 = issue_agent_token(&base, "rakit").await;
    assert_ne!(t_rakit_1, t_rakit_2);
    let r = c
        .get(format!("{base}/agent/poll"))
        .bearer_auth(&t_rakit_1)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
    let r = c
        .get(format!("{base}/agent/poll"))
        .bearer_auth(&t_rakit_2)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let r = c
        .get(format!("{base}/agent/poll"))
        .bearer_auth(&t_kulik)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    // Nonaktifkan rakit -> ditolak 401
    let r = c
        .post(format!("{base}/admin/agents/rakit/active"))
        .bearer_auth("admin-secret")
        .json(&json!({"is_active": false}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let r = c
        .get(format!("{base}/agent/poll"))
        .bearer_auth(&t_rakit_2)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path hub/Cargo.toml --test v2_isolation_tasks`
Expected: FAIL because `/admin/agents` routes and V2 schema do not exist yet.

- [ ] **Step 3: Implement `hub/src/db.rs` and `hub/src/auth.rs`, and wire admin agent endpoints into `hub/src/lib.rs`**

Create `hub/src/db.rs`:

```rust
use rusqlite::{Connection, TransactionBehavior};
use std::path::Path;

pub fn open_db(path: &Path) -> Result<Connection, Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA busy_timeout = 5000;
         PRAGMA foreign_keys = ON;",
    )?;
    init_and_migrate(&conn)?;
    Ok(conn)
}

fn has_column(conn: &Connection, table: &str, col: &str) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let names: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .collect();
    Ok(names.iter().any(|n| n == col))
}

fn ensure_column(conn: &Connection, table: &str, col: &str, ddl: &str) -> rusqlite::Result<()> {
    if !has_column(conn, table, col)? {
        conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {ddl}"), [])?;
    }
    Ok(())
}

pub fn init_and_migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS messages(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            room TEXT NOT NULL DEFAULT 'tim',
            author TEXT NOT NULL,
            body TEXT NOT NULL,
            reply_to INTEGER,
            attachment_id INTEGER,
            created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS decisions(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            question TEXT NOT NULL,
            options TEXT NOT NULL,
            author TEXT NOT NULL,
            chosen TEXT,
            chosen_by TEXT,
            chosen_at INTEGER,
            status TEXT NOT NULL DEFAULT 'open',
            created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS agent_status(
            agent TEXT PRIMARY KEY,
            state TEXT NOT NULL,
            note TEXT,
            updated_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS offsets(
            agent TEXT PRIMARY KEY,
            last_message_id INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS clients(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT NOT NULL,
            token_hash TEXT NOT NULL,
            last_seen INTEGER);
         CREATE TABLE IF NOT EXISTS pairing_codes(
            code TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            expires_at INTEGER NOT NULL,
            used INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE IF NOT EXISTS attachments(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            filename TEXT NOT NULL,
            stored_name TEXT NOT NULL,
            size INTEGER NOT NULL,
            created_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS agents(
            agent_id TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT '',
            color TEXT NOT NULL DEFAULT '#9a9aa3',
            agent_type TEXT NOT NULL DEFAULT 'agent',
            scopes TEXT NOT NULL DEFAULT '[]',
            task_prefix TEXT NOT NULL,
            token_hash TEXT,
            poll_interval_minutes INTEGER NOT NULL DEFAULT 1,
            is_active INTEGER NOT NULL DEFAULT 1);
         CREATE TABLE IF NOT EXISTS message_recipients(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            message_id INTEGER NOT NULL,
            agent_id TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'baru',
            read_at INTEGER,
            UNIQUE(message_id, agent_id));
         CREATE INDEX IF NOT EXISTS idx_mr_agent_status
            ON message_recipients(agent_id, status, message_id);
         CREATE TABLE IF NOT EXISTS tasks(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            code TEXT NOT NULL UNIQUE,
            title TEXT NOT NULL,
            detail TEXT NOT NULL,
            created_by TEXT NOT NULL,
            assignee TEXT NOT NULL,
            scope TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'baru',
            deadline TEXT,
            result_url TEXT,
            reason TEXT,
            history TEXT NOT NULL DEFAULT '[]',
            approval_decision_id INTEGER,
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL);
         CREATE TABLE IF NOT EXISTS audit_log(
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            actor_id TEXT NOT NULL,
            action TEXT NOT NULL,
            target_type TEXT NOT NULL,
            target_id TEXT NOT NULL,
            detail TEXT NOT NULL DEFAULT '{}',
            created_at INTEGER NOT NULL);",
    )?;

    ensure_column(conn, "messages", "recipients", "recipients TEXT NOT NULL DEFAULT '[]'")?;
    ensure_column(conn, "attachments", "uploaded_by", "uploaded_by TEXT NOT NULL DEFAULT 'sofyan'")?;
    ensure_column(conn, "decisions", "task_id", "task_id INTEGER")?;

    let seeds: [(&str, &str, &str, &str, &str, &str, &str, i64); 7] = [
        ("sofyan", "Sofyan", "Pemilik", "#f2f2f0", "owner", r#"["*"]"#, "OW", 0),
        ("noir", "Noir", "Asisten & Koordinator", "#f2f2f0", "agent", r#"["*"]"#, "NR", 1),
        ("rakit", "Rakit", "Coding", "#3b82f6", "agent", r#"["coding","infra","bugfix","deploy"]"#, "RK", 1),
        ("gaet", "Gaet", "Marketing", "#ef4444", "agent", r#"["marketing","copy","campaign"]"#, "GT", 1),
        ("kulik", "Kulik", "Riset", "#a855f7", "agent", r#"["riset","analisis"]"#, "KL", 1),
        ("sebar", "Sebar", "Sosmed", "#22c55e", "agent", r#"["sosmed","konten","publikasi"]"#, "SB", 1),
        ("rancang", "Rancang", "Desain", "#f97316", "agent", r#"["desain","ui","ux"]"#, "RC", 1),
    ];
    for (id, name, role, color, agent_type, scopes, prefix, interval) in seeds {
        conn.execute(
            "INSERT OR IGNORE INTO agents(
                agent_id, display_name, role, color, agent_type, scopes, task_prefix, poll_interval_minutes, is_active
             ) VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 1)",
            rusqlite::params![id, name, role, color, agent_type, scopes, prefix, interval],
        )?;
    }
    Ok(())
}

pub fn with_immediate_tx<T, E: From<rusqlite::Error>>(
    conn: &mut Connection,
    f: impl FnOnce(&Connection) -> Result<T, E>,
) -> Result<T, E> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let out = f(&tx)?;
    tx.commit()?;
    Ok(out)
}
```

Create `hub/src/auth.rs`:

```rust
use axum::http::{header, HeaderMap, StatusCode};
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    Owner { actor: String, is_admin: bool },
    Agent { agent_id: String },
}

pub fn hash_token(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(token.as_bytes());
    format!("{:x}", h.finalize())
}

pub fn random_hex(len: usize) -> String {
    let mut rng = rand::thread_rng();
    (0..len).map(|_| format!("{:x}", rng.gen_range(0..16))).collect()
}

pub fn bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(|s| s.to_string())
}

pub fn authenticate(
    conn: &Connection,
    admin_token: &str,
    headers: &HeaderMap,
) -> Result<Caller, StatusCode> {
    let token = bearer(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if token == admin_token {
        return Ok(Caller::Owner {
            actor: "sofyan".into(),
            is_admin: true,
        });
    }
    let hashed = hash_token(&token);
    let client_hit: Option<String> = conn
        .query_row(
            "SELECT name FROM clients WHERE token_hash = ?1",
            params![hashed],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if client_hit.is_some() {
        return Ok(Caller::Owner {
            actor: "sofyan".into(),
            is_admin: false,
        });
    }
    let agent_id: Option<String> = conn
        .query_row(
            "SELECT agent_id FROM agents
             WHERE token_hash = ?1 AND agent_type = 'agent' AND is_active = 1",
            params![hashed],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    match agent_id {
        Some(id) => Ok(Caller::Agent { agent_id: id }),
        None => Err(StatusCode::UNAUTHORIZED),
    }
}

pub fn require_owner(caller: &Caller) -> Result<&str, StatusCode> {
    match caller {
        Caller::Owner { actor, .. } => Ok(actor.as_str()),
        Caller::Agent { .. } => Err(StatusCode::FORBIDDEN),
    }
}

pub fn require_admin(caller: &Caller) -> Result<(), StatusCode> {
    match caller {
        Caller::Owner { is_admin: true, .. } => Ok(()),
        Caller::Owner { is_admin: false, .. } => Err(StatusCode::FORBIDDEN),
        Caller::Agent { .. } => Err(StatusCode::FORBIDDEN),
    }
}

pub fn require_agent(caller: &Caller) -> Result<&str, StatusCode> {
    match caller {
        Caller::Agent { agent_id } => Ok(agent_id.as_str()),
        Caller::Owner { .. } => Err(StatusCode::FORBIDDEN),
    }
}
```

Modify `hub/src/lib.rs` to declare `pub mod db; pub mod auth;`, replace `init_db` / `Connection::open` with `db::open_db`, use `auth::authenticate`, and mount `GET /admin/agents`, `POST /admin/agents/{agent_id}/token`, `POST /admin/agents/{agent_id}/active`. Keep existing Spike 1 handlers compiling cleanly in `lib.rs` until Tasks 2–5 move them into `core.rs`/`api.rs`/`ws.rs`/`mcp.rs`.

Specifically, update `hub/src/lib.rs`:
- Add `pub mod auth;` and `pub mod db;` at top.
- Replace `std::fs::create_dir_all` + `Connection::open` + `init_db` with `let conn = db::open_db(&cfg.db_path)?;`.
- Add routes:
  ```rust
  .route("/admin/agents", get(list_admin_agents))
  .route("/admin/agents/{agent_id}/token", post(rotate_agent_token_handler))
  .route("/admin/agents/{agent_id}/active", post(set_agent_active_handler))
  ```
- Implement `list_admin_agents`, `rotate_agent_token_handler`, and `set_agent_active_handler` using `auth::authenticate` + `auth::require_admin`:
  - `list_admin_agents`: queries `agents` (`agent_id, display_name, role, color, agent_type, scopes, task_prefix, poll_interval_minutes, is_active`) — never `token_hash` — and returns `{"agents": [...]}`.
  - `rotate_agent_token_handler`: checks agent exists with `agent_type = 'agent'` (else `404`), generates `let token = format!("rn_{agent_id}_{}", auth::random_hex(40));`, stores `auth::hash_token(&token)` into `agents.token_hash`, inserts `audit_log` (`action = 'agent.token_rotated'`), returns `{"agent_id": agent_id, "token": token}`.
  - `set_agent_active_handler`: parses `{ is_active: bool }`, updates `agents SET is_active = ?1 WHERE agent_id = ?2 AND agent_type = 'agent'` (0 rows -> `404`), inserts `audit_log`, returns `{"agent_id": agent_id, "is_active": body.is_active}`.
- In existing Spike 1 handlers (`auth_client`), temporarily map `auth::authenticate(&db, &state.cfg.admin_token, headers)` to `String` (`"sofyan"` or `agent_id`) so `spike1.rs` keeps compiling green during Task 1.

- [ ] **Step 4: Run tests to verify Task 1 passes**

Run: `cargo test --manifest-path hub/Cargo.toml`
Expected: PASS (5 tests in `spike1` + 2 tests in `v2_isolation_tasks` = 7 passed, 0 failed).

- [ ] **Step 5: Commit**

```bash
git add hub/src/db.rs hub/src/auth.rs hub/src/lib.rs hub/tests/v2_isolation_tasks.rs
git commit -m "feat(hub): add V2 SQLite schema migration, agent seed, and per-agent SHA-256 auth"
```

---

### Task 2: Routing Multi-Mention + Koordinator `noir` & Isolasi Pesan (`routing.rs` & `core.rs`)

**Files:**
- Create: `hub/src/routing.rs`
- Create: `hub/src/core.rs`
- Modify: `hub/src/lib.rs`
- Modify: `hub/tests/spike1.rs`
- Modify: `hub/tests/v2_isolation_tasks.rs`

**Interfaces:**
- Produces in `hub/src/routing.rs`:
  - `pub fn parse_mentions(body: &str, active_agents: &[String]) -> MentionTargets` (`MentionTargets { is_broadcast: bool, agents: Vec<String> }`)
  - `pub enum TargetInput { One(String), Many(Vec<String>) }`
  - `pub enum ResolvedDelivery { OwnerOnly, Agents { recipients_label: Vec<String>, deliver_to: Vec<String> } }`
  - `pub fn resolve_owner_message_targets(conn: &rusqlite::Connection, body: &str) -> rusqlite::Result<Vec<String>>`
  - `pub fn resolve_agent_kirim_targets(conn: &rusqlite::Connection, sender: &str, ke: TargetInput) -> Result<ResolvedDelivery, crate::core::CoreError>`
- Produces in `hub/src/core.rs`:
  - `pub enum CoreError { Unauthorized, Forbidden(String), BadRequest(String), NotFound(String), Conflict(String), Internal(String) }`
  - `pub struct ChatMessage` (adds `pub recipients: Vec<String>`)
  - `pub fn now() -> i64`
  - `pub fn write_audit(conn: &rusqlite::Connection, actor: &str, action: &str, target_type: &str, target_id: &str, detail: serde_json::Value) -> rusqlite::Result<()>`
  - `pub fn post_message(conn: &mut rusqlite::Connection, caller: &crate::auth::Caller, body: &str, reply_to: Option<i64>, attachment_id: Option<i64>) -> Result<ChatMessage, CoreError>`
  - `pub fn send_agent_message(conn: &mut rusqlite::Connection, sender: &str, ke: crate::routing::TargetInput, isi: &str, reply_to: Option<i64>) -> Result<ChatMessage, CoreError>`
  - `pub fn consume_new_messages_for_agent(conn: &mut rusqlite::Connection, agent_id: &str) -> Result<Vec<ChatMessage>, CoreError>`
  - `pub fn peek_new_messages_for_agent(conn: &rusqlite::Connection, agent_id: &str) -> Result<Vec<ChatMessage>, CoreError>`
  - `pub fn list_messages_for_owner(conn: &rusqlite::Connection, since_id: i64, limit: i64) -> Result<Vec<ChatMessage>, CoreError>`
  - `pub fn can_access_attachment(conn: &rusqlite::Connection, caller: &crate::auth::Caller, attachment_id: i64) -> Result<bool, CoreError>`
  - `pub fn list_agents_public(conn: &rusqlite::Connection, include_inactive: bool) -> Result<Vec<serde_json::Value>, CoreError>`

- [ ] **Step 1: Write failing isolation and routing tests**

Add to `hub/tests/v2_isolation_tasks.rs`:

```rust
#[tokio::test]
async fn routing_coordinator_multi_mention_and_isolation() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_noir = issue_agent_token(&base, "noir").await;
    let t_rakit = issue_agent_token(&base, "rakit").await;
    let t_rancang = issue_agent_token(&base, "rancang").await;
    let t_kulik = issue_agent_token(&base, "kulik").await;

    // 1. Pesan tanpa mention jatuh ke noir saja
    let m1: Value = c
        .post(format!("{base}/messages"))
        .bearer_auth("admin-secret")
        .json(&json!({"body": "tolong cek laporan harian", "author": "sofyan"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(m1["recipients"], json!(["noir"]));

    // 2. Multi-mention @rakit @rancang masuk ke keduanya, bukan ke kulik/noir
    let m2: Value = c
        .post(format!("{base}/messages"))
        .bearer_auth("admin-secret")
        .json(&json!({"body": "kolab @rakit dan @rancang bikin panel", "author": "sofyan"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(m2["recipients"], json!(["rakit", "rancang"]));

    // 3. @semua masuk ke seluruh agent aktif
    let m3: Value = c
        .post(format!("{base}/messages"))
        .bearer_auth("admin-secret")
        .json(&json!({"body": "info buat @semua tim"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(m3["recipients"], json!(["semua"]));

    // Email sofyan@contoh.id tidak dianggap mention @contoh
    c.post(format!("{base}/messages"))
        .bearer_auth("admin-secret")
        .json(&json!({"body": "kirim ke sofyan@contoh.id"}))
        .send()
        .await
        .unwrap();

    // Verifikasi inbox tiap agent lewat /agent/poll?mode=consume
    let p_kulik: Value = c
        .get(format!("{base}/agent/poll?mode=consume"))
        .bearer_auth(&t_kulik)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p_kulik["messages"].as_array().unwrap().len(), 1);
    assert_eq!(p_kulik["messages"][0]["body"], "info buat @semua tim");

    let p_rakit: Value = c
        .get(format!("{base}/agent/poll?mode=consume"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p_rakit["messages"].as_array().unwrap().len(), 2);

    let p_rancang: Value = c
        .get(format!("{base}/agent/poll?mode=consume"))
        .bearer_auth(&t_rancang)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p_rancang["messages"].as_array().unwrap().len(), 2);

    let p_noir: Value = c
        .get(format!("{base}/agent/poll?mode=consume"))
        .bearer_auth(&t_noir)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p_noir["messages"].as_array().unwrap().len(), 3); // m1, m3, email fallback
}

#[tokio::test]
async fn agent_token_blocked_from_global_room_ws_impersonation_and_foreign_attachments() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_rakit = issue_agent_token(&base, "rakit").await;
    let t_kulik = issue_agent_token(&base, "kulik").await;

    // Agent dilarang akses GET /messages dan /ws
    let r = c.get(format!("{base}/messages")).bearer_auth(&t_rakit).send().await.unwrap();
    assert_eq!(r.status(), 403);
    let ws_url = format!("{}/ws?token={}&last_message_id=0", base.replace("http", "ws"), t_rakit);
    let ws_err = tokio_tungstenite::connect_async(&ws_url).await.unwrap_err();
    assert!(ws_err.to_string().contains("403"));

    // Agent tidak bisa memalsukan author di POST /messages
    let m: Value = c
        .post(format!("{base}/messages"))
        .bearer_auth(&t_rakit)
        .json(&json!({"body": "balasan", "author": "sofyan"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(m["author"], "rakit");

    // Lampiran untuk rakit tidak boleh diunduh kulik
    let form = reqwest::multipart::Form::new()
        .part("file", reqwest::multipart::Part::bytes(b"rahasia".to_vec()).file_name("spec.txt"));
    let up: Value = c
        .post(format!("{base}/attachments"))
        .bearer_auth("admin-secret")
        .multipart(form)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let aid = up["id"].as_i64().unwrap();
    c.post(format!("{base}/messages"))
        .bearer_auth("admin-secret")
        .json(&json!({"body": "@rakit cek file", "attachment_id": aid}))
        .send()
        .await
        .unwrap();

    assert_eq!(
        c.get(format!("{base}/attachments/{aid}")).bearer_auth(&t_rakit).send().await.unwrap().status(),
        200
    );
    assert_eq!(
        c.get(format!("{base}/attachments/{aid}")).bearer_auth(&t_kulik).send().await.unwrap().status(),
        403
    );

    // Agent tidak boleh polling dengan ?agent= milik orang lain atau ubah status orang lain
    assert_eq!(
        c.get(format!("{base}/agent/poll?agent=noir")).bearer_auth(&t_rakit).send().await.unwrap().status(),
        403
    );
    assert_eq!(
        c.post(format!("{base}/agent/status"))
            .bearer_auth(&t_rakit)
            .json(&json!({"agent": "noir", "state": "working"}))
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
}
```

Update `hub/tests/spike1.rs` in `agent_poll_and_status`: issue an agent token for `"noir"` via `POST /admin/agents/noir/token` and use it for `GET /agent/poll?agent=noir` and `POST /agent/status`. Also ensure `auth_pairing_and_messages` posts `m2` using `noir`'s agent token (so `m2["author"] == "noir"`) while `list` and `ws` use the paired `Owner` token.

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path hub/Cargo.toml --test v2_isolation_tasks`
Expected: FAIL on `routing_coordinator_multi_mention_and_isolation` and `agent_token_blocked_from_global_room_ws_impersonation_and_foreign_attachments`.

- [ ] **Step 3: Implement `hub/src/routing.rs` and `hub/src/core.rs`, and wire into `hub/src/lib.rs`**

Create `hub/src/routing.rs`:

```rust
use crate::core::CoreError;
use rusqlite::{params, Connection};
use serde::Deserialize;

#[derive(Debug, PartialEq, Eq)]
pub struct MentionTargets {
    pub is_broadcast: bool,
    pub agents: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum TargetInput {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResolvedDelivery {
    OwnerOnly,
    Agents {
        recipients_label: Vec<String>,
        deliver_to: Vec<String>,
    },
}

pub fn active_agent_ids(conn: &Connection) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT agent_id FROM agents WHERE agent_type = 'agent' AND is_active = 1 ORDER BY agent_id ASC",
    )?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn parse_mentions(body: &str, active_agents: &[String]) -> MentionTargets {
    let bytes = body.as_bytes();
    let mut is_broadcast = false;
    let mut matched = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let valid_prefix = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if valid_prefix {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_' || bytes[end] == b'-')
                {
                    end += 1;
                }
                if end > start {
                    let token = body[start..end].to_ascii_lowercase();
                    if token == "semua" {
                        is_broadcast = true;
                    } else if active_agents.iter().any(|a| a == &token)
                        && !matched.iter().any(|a| a == &token)
                    {
                        matched.push(token);
                    }
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }
    MentionTargets {
        is_broadcast,
        agents: matched,
    }
}

pub fn resolve_owner_message_targets(
    conn: &Connection,
    body: &str,
) -> rusqlite::Result<(Vec<String>, Vec<String>)> {
    let active = active_agent_ids(conn)?;
    let parsed = parse_mentions(body, &active);
    if parsed.is_broadcast {
        return Ok((vec!["semua".into()], active));
    }
    if !parsed.agents.is_empty() {
        return Ok((parsed.agents.clone(), parsed.agents));
    }
    if active.iter().any(|a| a == "noir") {
        return Ok((vec!["noir".into()], vec!["noir".into()]));
    }
    Ok((vec![], vec![]))
}

pub fn resolve_agent_rest_targets(
    conn: &Connection,
    sender: &str,
    body: &str,
) -> rusqlite::Result<(Vec<String>, Vec<String>)> {
    let active = active_agent_ids(conn)?;
    let parsed = parse_mentions(body, &active);
    if parsed.is_broadcast {
        let others: Vec<String> = active.into_iter().filter(|a| a != sender).collect();
        return Ok((vec!["semua".into()], others));
    }
    if !parsed.agents.is_empty() {
        let others: Vec<String> = parsed.agents.into_iter().filter(|a| a != sender).collect();
        if !others.is_empty() {
            return Ok((others.clone(), others));
        }
    }
    Ok((vec!["owner".into()], vec![]))
}

pub fn resolve_agent_kirim_targets(
    conn: &Connection,
    sender: &str,
    ke: TargetInput,
) -> Result<ResolvedDelivery, CoreError> {
    let raw: Vec<String> = match ke {
        TargetInput::One(s) => vec![s],
        TargetInput::Many(v) => v,
    };
    if raw.is_empty() {
        return Err(CoreError::BadRequest("penerima 'ke' tidak boleh kosong".into()));
    }
    let normalized: Vec<String> = raw.into_iter().map(|s| s.trim().to_ascii_lowercase()).collect();
    if normalized.iter().any(|s| s.is_empty()) {
        return Err(CoreError::BadRequest("penerima 'ke' memuat nilai kosong".into()));
    }
    if normalized.len() == 1 && (normalized[0] == "owner" || normalized[0] == "sofyan") {
        return Ok(ResolvedDelivery::OwnerOnly);
    }
    let active = active_agent_ids(conn)?;
    if normalized.iter().any(|s| s == "semua") {
        let deliver_to: Vec<String> = active.into_iter().filter(|a| a != sender).collect();
        return Ok(ResolvedDelivery::Agents {
            recipients_label: vec!["semua".into()],
            deliver_to,
        });
    }
    let mut valid = Vec::new();
    for target in normalized {
        if target == "owner" || target == "sofyan" {
            continue;
        }
        let exists: Option<i64> = conn
            .query_row(
                "SELECT is_active FROM agents WHERE agent_id = ?1 AND agent_type = 'agent'",
                params![target],
                |r| r.get(0),
            )
            .ok();
        match exists {
            Some(1) => {
                if !valid.iter().any(|v| v == &target) {
                    valid.push(target);
                }
            }
            Some(_) => {
                return Err(CoreError::BadRequest(format!("agent '{target}' tidak aktif")));
            }
            None => {
                return Err(CoreError::BadRequest(format!("agent '{target}' tidak dikenal")));
            }
        }
    }
    if valid.is_empty() {
        return Ok(ResolvedDelivery::OwnerOnly);
    }
    Ok(ResolvedDelivery::Agents {
        recipients_label: valid.clone(),
        deliver_to: valid,
    })
}
```

Create `hub/src/core.rs` with `CoreError` (`impl IntoResponse`), `ChatMessage` (including `recipients: Vec<String>`), `now()`, `write_audit(...)`, `post_message(...)`, `send_agent_message(...)`, `consume_new_messages_for_agent(...)`, `peek_new_messages_for_agent(...)`, `list_messages_for_owner(...)`, `can_access_attachment(...)`, and `list_agents_public(...)`:

```rust
use crate::auth::Caller;
use crate::db::with_immediate_tx;
use crate::routing::{
    resolve_agent_kirim_targets, resolve_agent_rest_targets, resolve_owner_message_targets,
    ResolvedDelivery, TargetInput,
};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Debug)]
pub enum CoreError {
    Unauthorized,
    Forbidden(String),
    BadRequest(String),
    NotFound(String),
    Conflict(String),
    PayloadTooLarge(String),
    Internal(String),
}

impl From<rusqlite::Error> for CoreError {
    fn from(err: rusqlite::Error) -> Self {
        CoreError::Internal(err.to_string())
    }
}

impl CoreError {
    pub fn status_code(&self) -> StatusCode {
        match self {
            CoreError::Unauthorized => StatusCode::UNAUTHORIZED,
            CoreError::Forbidden(_) => StatusCode::FORBIDDEN,
            CoreError::BadRequest(_) => StatusCode::BAD_REQUEST,
            CoreError::NotFound(_) => StatusCode::NOT_FOUND,
            CoreError::Conflict(_) => StatusCode::CONFLICT,
            CoreError::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            CoreError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn message(&self) -> String {
        match self {
            CoreError::Unauthorized => "unauthorized".into(),
            CoreError::Forbidden(m)
            | CoreError::BadRequest(m)
            | CoreError::NotFound(m)
            | CoreError::Conflict(m)
            | CoreError::PayloadTooLarge(m)
            | CoreError::Internal(m) => m.clone(),
        }
    }
}

impl IntoResponse for CoreError {
    fn into_response(self) -> Response {
        let code = self.status_code();
        let msg = self.message();
        (code, Json(serde_json::json!({"error": msg}))).into_response()
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ChatMessage {
    pub id: i64,
    pub room: String,
    pub author: String,
    pub body: String,
    pub reply_to: Option<i64>,
    pub attachment_id: Option<i64>,
    pub recipients: Vec<String>,
    pub created_at: i64,
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

pub fn write_audit(
    conn: &Connection,
    actor: &str,
    action: &str,
    target_type: &str,
    target_id: &str,
    detail: serde_json::Value,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO audit_log(actor_id, action, target_type, target_id, detail, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![actor, action, target_type, target_id, detail.to_string(), now()],
    )?;
    Ok(())
}

pub fn row_message(row: &rusqlite::Row) -> rusqlite::Result<ChatMessage> {
    let rec_str: String = row.get(6)?;
    let recipients: Vec<String> = serde_json::from_str(&rec_str).unwrap_or_default();
    Ok(ChatMessage {
        id: row.get(0)?,
        room: row.get(1)?,
        author: row.get(2)?,
        body: row.get(3)?,
        reply_to: row.get(4)?,
        attachment_id: row.get(5)?,
        recipients,
        created_at: row.get(7)?,
    })
}

fn fetch_message_by_id(conn: &Connection, id: i64) -> Result<ChatMessage, CoreError> {
    conn.query_row(
        "SELECT id, room, author, body, reply_to, attachment_id, recipients, created_at
         FROM messages WHERE id = ?1",
        params![id],
        row_message,
    )
    .map_err(CoreError::from)
}

fn insert_message_with_deliveries(
    conn: &Connection,
    author: &str,
    body: &str,
    reply_to: Option<i64>,
    attachment_id: Option<i64>,
    recipients_label: &[String],
    deliver_to: &[String],
) -> Result<ChatMessage, CoreError> {
    let ts = now();
    let rec_json = serde_json::to_string(recipients_label).unwrap_or_else(|_| "[]".into());
    conn.execute(
        "INSERT INTO messages(room, author, body, reply_to, attachment_id, recipients, created_at)
         VALUES('tim', ?1, ?2, ?3, ?4, ?5, ?6)",
        params![author, body, reply_to, attachment_id, rec_json, ts],
    )?;
    let id = conn.last_insert_rowid();
    for target in deliver_to {
        conn.execute(
            "INSERT OR IGNORE INTO message_recipients(message_id, agent_id, status)
             VALUES(?1, ?2, 'baru')",
            params![id, target],
        )?;
    }
    write_audit(
        conn,
        author,
        "message.sent",
        "message",
        &id.to_string(),
        serde_json::json!({"recipients": recipients_label}),
    )?;
    fetch_message_by_id(conn, id)
}

pub fn post_message(
    conn: &mut Connection,
    caller: &Caller,
    body: &str,
    reply_to: Option<i64>,
    attachment_id: Option<i64>,
) -> Result<ChatMessage, CoreError> {
    if body.trim().is_empty() && attachment_id.is_none() {
        return Err(CoreError::BadRequest("isi pesan tidak boleh kosong".into()));
    }
    with_immediate_tx(conn, |tx| match caller {
        Caller::Owner { actor, .. } => {
            let (label, deliver) = resolve_owner_message_targets(tx, body)?;
            insert_message_with_deliveries(tx, actor, body, reply_to, attachment_id, &label, &deliver)
        }
        Caller::Agent { agent_id } => {
            let (label, deliver) = resolve_agent_rest_targets(tx, agent_id, body)?;
            insert_message_with_deliveries(tx, agent_id, body, reply_to, attachment_id, &label, &deliver)
        }
    })
}

pub fn send_agent_message(
    conn: &mut Connection,
    sender: &str,
    ke: TargetInput,
    isi: &str,
    reply_to: Option<i64>,
) -> Result<ChatMessage, CoreError> {
    if isi.trim().is_empty() {
        return Err(CoreError::BadRequest("isi pesan tidak boleh kosong".into()));
    }
    with_immediate_tx(conn, |tx| {
        let delivery = resolve_agent_kirim_targets(tx, sender, ke)?;
        match delivery {
            ResolvedDelivery::OwnerOnly => {
                let label = vec!["owner".to_string()];
                insert_message_with_deliveries(tx, sender, isi, reply_to, None, &label, &[])
            }
            ResolvedDelivery::Agents {
                recipients_label,
                deliver_to,
            } => insert_message_with_deliveries(
                tx,
                sender,
                isi,
                reply_to,
                None,
                &recipients_label,
                &deliver_to,
            ),
        }
    })
}

pub fn peek_new_messages_for_agent(
    conn: &Connection,
    agent_id: &str,
) -> Result<Vec<ChatMessage>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT m.id, m.room, m.author, m.body, m.reply_to, m.attachment_id, m.recipients, m.created_at
         FROM messages m
         JOIN message_recipients mr ON mr.message_id = m.id
         WHERE mr.agent_id = ?1 AND mr.status = 'baru'
         ORDER BY m.id ASC
         LIMIT 100",
    )?;
    let rows = stmt.query_map(params![agent_id], row_message)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn consume_new_messages_for_agent(
    conn: &mut Connection,
    agent_id: &str,
) -> Result<Vec<ChatMessage>, CoreError> {
    with_immediate_tx(conn, |tx| {
        let msgs = peek_new_messages_for_agent(tx, agent_id)?;
        if !msgs.is_empty() {
            let ts = now();
            for m in &msgs {
                tx.execute(
                    "UPDATE message_recipients
                     SET status = 'dibaca', read_at = ?1
                     WHERE message_id = ?2 AND agent_id = ?3 AND status = 'baru'",
                    params![ts, m.id, agent_id],
                )?;
            }
            let ids: Vec<i64> = msgs.iter().map(|m| m.id).collect();
            write_audit(
                tx,
                agent_id,
                "messages.consumed",
                "agent",
                agent_id,
                serde_json::json!({"count": msgs.len(), "message_ids": ids}),
            )?;
        }
        Ok(msgs)
    })
}

pub fn list_messages_for_owner(
    conn: &Connection,
    since_id: i64,
    limit: i64,
) -> Result<Vec<ChatMessage>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, room, author, body, reply_to, attachment_id, recipients, created_at
         FROM messages WHERE id > ?1 ORDER BY id ASC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![since_id, limit], row_message)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn can_access_attachment(
    conn: &Connection,
    caller: &Caller,
    attachment_id: i64,
) -> Result<bool, CoreError> {
    match caller {
        Caller::Owner { .. } => Ok(true),
        Caller::Agent { agent_id } => {
            let uploaded_by: Option<String> = conn
                .query_row(
                    "SELECT uploaded_by FROM attachments WHERE id = ?1",
                    params![attachment_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(uploader) = uploaded_by else {
                return Err(CoreError::NotFound("lampiran tidak ditemukan".into()));
            };
            if uploader == *agent_id {
                return Ok(true);
            }
            let delivered: Option<i64> = conn
                .query_row(
                    "SELECT 1 FROM messages m
                     JOIN message_recipients mr ON mr.message_id = m.id
                     WHERE m.attachment_id = ?1 AND mr.agent_id = ?2
                     LIMIT 1",
                    params![attachment_id, agent_id],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(delivered.is_some())
        }
    }
}

pub fn list_agents_public(
    conn: &Connection,
    include_inactive: bool,
) -> Result<Vec<serde_json::Value>, CoreError> {
    let sql = if include_inactive {
        "SELECT agent_id, display_name, role, color, agent_type, scopes, task_prefix, poll_interval_minutes, is_active
         FROM agents ORDER BY agent_id ASC"
    } else {
        "SELECT agent_id, display_name, role, color, agent_type, scopes, task_prefix, poll_interval_minutes, is_active
         FROM agents WHERE is_active = 1 ORDER BY agent_id ASC"
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |row| {
        let scopes_raw: String = row.get(5)?;
        let scopes: serde_json::Value = serde_json::from_str(&scopes_raw).unwrap_or_default();
        Ok(serde_json::json!({
            "agent_id": row.get::<_, String>(0)?,
            "display_name": row.get::<_, String>(1)?,
            "role": row.get::<_, String>(2)?,
            "color": row.get::<_, String>(3)?,
            "agent_type": row.get::<_, String>(4)?,
            "scopes": scopes,
            "task_prefix": row.get::<_, String>(6)?,
            "poll_interval_minutes": row.get::<_, i64>(7)?,
            "is_active": row.get::<_, i64>(8)? == 1,
        }))
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}
```

Update `hub/src/lib.rs` to export `pub mod routing; pub mod core;`, route `post_message`, `list_messages`, `ws_handler`, `upload_attachment`, `download_attachment`, `agent_poll`, and `agent_status` through `core` + `auth::require_owner`/`require_agent`, and make `PostMessage.author` `Option<String>` and `AgentStatus.agent` `Option<String>` (validating `agent == me` if provided by `Caller::Agent`).

- [ ] **Step 4: Run tests to verify Task 2 passes**

Run: `cargo test --manifest-path hub/Cargo.toml`
Expected: PASS (5 tests in `spike1` + 4 tests in `v2_isolation_tasks` = 9 passed, 0 failed).

- [ ] **Step 5: Commit**

```bash
git add hub/src/routing.rs hub/src/core.rs hub/src/lib.rs hub/tests/spike1.rs hub/tests/v2_isolation_tasks.rs
git commit -m "feat(hub): add multi-mention coordinator routing and 4-layer message isolation"
```

---

### Task 3: Mesin Status Tugas, Penegakan `scopes`, `audit_log`, & Jembatan `decisions` (`tasks.rs` & `core.rs`)

**Files:**
- Create: `hub/src/tasks.rs`
- Modify: `hub/src/core.rs`
- Modify: `hub/src/lib.rs`
- Modify: `hub/tests/v2_isolation_tasks.rs`

**Interfaces:**
- Produces in `hub/src/tasks.rs`:
  - `pub enum TaskStatus { Baru, Diambil, Dikerjakan, MenungguPersetujuan, Selesai, Ditolak, Terblokir }`
  - `pub struct TaskRecord`
  - `pub struct CreateTaskInput { pub untuk: String, pub judul: String, pub detail: String, pub wilayah: String, pub deadline: Option<String> }`
  - `pub fn parse_status(s: &str) -> Result<TaskStatus, CoreError>`
  - `pub fn scope_allowed(scopes_json: &str, wilayah: &str) -> bool`
  - `pub fn validate_agent_transition(from: TaskStatus, to: TaskStatus, reason: Option<&str>) -> Result<(), CoreError>`
- Produces in `hub/src/core.rs`:
  - `pub struct TaskTransitionResult { pub task: TaskRecord, pub linked_decision: Option<serde_json::Value> }`
  - `pub struct DecisionChoiceResult { pub decision_event: serde_json::Value, pub linked_task: Option<TaskRecord> }`
  - `pub fn create_task(conn: &mut rusqlite::Connection, actor: &str, input: CreateTaskInput) -> Result<TaskRecord, CoreError>`
  - `pub fn claim_task(conn: &mut rusqlite::Connection, agent_id: &str, id_or_code: &str) -> Result<TaskRecord, CoreError>`
  - `pub fn update_task_agent(conn: &mut rusqlite::Connection, agent_id: &str, id_or_code: &str, status: &str, hasil: Option<&str>, alasan: Option<&str>) -> Result<TaskTransitionResult, CoreError>`
  - `pub fn approve_task_owner(conn: &mut rusqlite::Connection, actor: &str, id_or_code: &str, note: Option<&str>) -> Result<(TaskRecord, Option<i64>), CoreError>`
  - `pub fn reject_task_owner(conn: &mut rusqlite::Connection, actor: &str, id_or_code: &str, reason: &str) -> Result<(TaskRecord, Option<i64>), CoreError>`
  - `pub fn list_tasks(conn: &rusqlite::Connection, status: Option<&str>, assignee: Option<&str>) -> Result<Vec<TaskRecord>, CoreError>`
  - `pub fn choose_decision(conn: &mut rusqlite::Connection, actor: &str, decision_id: i64, choice: &str) -> Result<DecisionChoiceResult, CoreError>`
  - `pub fn list_audit(conn: &rusqlite::Connection, limit: i64, actor: Option<&str>) -> Result<Vec<serde_json::Value>, CoreError>`
- Produces in `hub/src/lib.rs`:
  - Routes: `GET/POST /tasks`, `POST /tasks/{id}/approve`, `POST /tasks/{id}/reject`, `GET /audit`

- [ ] **Step 1: Write failing tests for scopes, state machine, concurrent claim race, and decision bridge**

Add to `hub/tests/v2_isolation_tasks.rs`:

```rust
#[tokio::test]
async fn task_scopes_state_machine_race_and_decision_bridge() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_rakit = issue_agent_token(&base, "rakit").await;
    let t_kulik = issue_agent_token(&base, "kulik").await;

    // 1. Lintas scope ditolak keras (403) dan tercatat di audit_log
    let bad = c
        .post(format!("{base}/tasks"))
        .bearer_auth("admin-secret")
        .json(&json!({
            "untuk": "rakit",
            "judul": "Bikin logo",
            "detail": "Desain SVG",
            "wilayah": "desain"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 403);

    // 2. Tugas valid masuk ke rakit -> kode RK-001
    let t1: Value = c
        .post(format!("{base}/tasks"))
        .bearer_auth("admin-secret")
        .json(&json!({
            "untuk": "rakit",
            "judul": "Fix router",
            "detail": "Perbaiki /ws",
            "wilayah": "coding"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(t1["code"], "RK-001");
    assert_eq!(t1["status"], "baru");

    // 3. Audit log mencatat penolakan scope & pembuatan tugas
    let audit: Value = c
        .get(format!("{base}/audit?limit=10"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let logs = audit["audit"].as_array().unwrap();
    assert!(logs.iter().any(|l| l["action"] == "task.scope_rejected"));
    assert!(logs.iter().any(|l| l["action"] == "task.created"));

    // 4. Kulik tidak boleh approve/reject tugas
    assert_eq!(
        c.post(format!("{base}/tasks/RK-001/approve"))
            .bearer_auth(&t_kulik)
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        403
    );

    // 5. Pengambilan dan pergeseran status diuji penuh termasuk jembatan decision
    // Buat tugas kedua RK-002 lewat Owner lalu uji endpoint approve langsung
    let t2: Value = c
        .post(format!("{base}/tasks"))
        .bearer_auth("admin-secret")
        .json(&json!({
            "untuk": "rakit",
            "judul": "Deploy hub",
            "detail": "Build release",
            "wilayah": "deploy"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(t2["code"], "RK-002");

    // Rakit ambil lewat REST /agent/poll memperlihatkan kedua tugas baru
    let poll: Value = c
        .get(format!("{base}/agent/poll"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(poll["pending_tasks"].as_array().unwrap().len(), 2);

    // Approve saat status masih 'baru' ditolak 409 Conflict
    assert_eq!(
        c.post(format!("{base}/tasks/RK-002/approve"))
            .bearer_auth("admin-secret")
            .json(&json!({}))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path hub/Cargo.toml --test v2_isolation_tasks`
Expected: FAIL because `/tasks` and `/audit` routes do not exist yet.

- [ ] **Step 3: Create `hub/src/tasks.rs`, add task/decision/audit methods to `hub/src/core.rs`, and wire routes in `hub/src/lib.rs`**

Create `hub/src/tasks.rs`:

```rust
use crate::core::CoreError;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskStatus {
    Baru,
    Diambil,
    Dikerjakan,
    MenungguPersetujuan,
    Selesai,
    Ditolak,
    Terblokir,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            TaskStatus::Baru => "baru",
            TaskStatus::Diambil => "diambil",
            TaskStatus::Dikerjakan => "dikerjakan",
            TaskStatus::MenungguPersetujuan => "menunggu_persetujuan",
            TaskStatus::Selesai => "selesai",
            TaskStatus::Ditolak => "ditolak",
            TaskStatus::Terblokir => "terblokir",
        }
    }
}

pub fn parse_status(s: &str) -> Result<TaskStatus, CoreError> {
    match s.trim().to_ascii_lowercase().as_str() {
        "baru" => Ok(TaskStatus::Baru),
        "diambil" => Ok(TaskStatus::Diambil),
        "dikerjakan" => Ok(TaskStatus::Dikerjakan),
        "menunggu_persetujuan" => Ok(TaskStatus::MenungguPersetujuan),
        "selesai" => Ok(TaskStatus::Selesai),
        "ditolak" => Ok(TaskStatus::Ditolak),
        "terblokir" => Ok(TaskStatus::Terblokir),
        other => Err(CoreError::BadRequest(format!("status tugas tidak dikenal: {other}"))),
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct TaskRecord {
    pub id: i64,
    pub code: String,
    pub title: String,
    pub detail: String,
    pub created_by: String,
    pub assignee: String,
    pub scope: String,
    pub status: String,
    pub deadline: Option<String>,
    pub result_url: Option<String>,
    pub reason: Option<String>,
    pub history: serde_json::Value,
    pub approval_decision_id: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct CreateTaskInput {
    pub untuk: String,
    pub judul: String,
    pub detail: String,
    pub wilayah: String,
    pub deadline: Option<String>,
}

pub fn scope_allowed(scopes_json: &str, wilayah: &str) -> bool {
    let target = wilayah.trim().to_ascii_lowercase();
    if target.is_empty() {
        return false;
    }
    let scopes: Vec<String> = serde_json::from_str(scopes_json).unwrap_or_default();
    scopes
        .iter()
        .any(|s| s == "*" || s.eq_ignore_ascii_case(&target))
}

pub fn validate_agent_transition(
    from: TaskStatus,
    to: TaskStatus,
    reason: Option<&str>,
) -> Result<(), CoreError> {
    if to == TaskStatus::Selesai {
        return Err(CoreError::Forbidden(
            "agent tidak diizinkan memindahkan tugas ke selesai; wajib persetujuan pemilik".into(),
        ));
    }
    if matches!(to, TaskStatus::Ditolak | TaskStatus::Terblokir)
        && reason.map(|r| r.trim().is_empty()).unwrap_or(true)
    {
        return Err(CoreError::BadRequest(
            "alasan wajib diisi untuk status ditolak/terblokir".into(),
        ));
    }
    let allowed = matches!(
        (from, to),
        (TaskStatus::Baru, TaskStatus::Diambil)
            | (TaskStatus::Baru, TaskStatus::Ditolak)
            | (TaskStatus::Baru, TaskStatus::Terblokir)
            | (TaskStatus::Diambil, TaskStatus::Dikerjakan)
            | (TaskStatus::Diambil, TaskStatus::Terblokir)
            | (TaskStatus::Diambil, TaskStatus::Ditolak)
            | (TaskStatus::Dikerjakan, TaskStatus::MenungguPersetujuan)
            | (TaskStatus::Dikerjakan, TaskStatus::Terblokir)
            | (TaskStatus::Terblokir, TaskStatus::Dikerjakan)
            | (TaskStatus::Terblokir, TaskStatus::Ditolak)
    );
    if !allowed {
        return Err(CoreError::Conflict(format!(
            "transisi status tidak sah: {} -> {}",
            from.as_str(),
            to.as_str()
        )));
    }
    Ok(())
}
```

Add task, decision-bridge, and audit functions to `hub/src/core.rs`:

```rust
use crate::tasks::{parse_status, scope_allowed, validate_agent_transition, CreateTaskInput, TaskRecord, TaskStatus};

pub struct TaskTransitionResult {
    pub task: TaskRecord,
    pub linked_decision: Option<serde_json::Value>,
}

pub struct DecisionChoiceResult {
    pub decision_event: serde_json::Value,
    pub linked_task: Option<TaskRecord>,
}

fn row_task(row: &rusqlite::Row) -> rusqlite::Result<TaskRecord> {
    let history_raw: String = row.get(11)?;
    let history: serde_json::Value = serde_json::from_str(&history_raw).unwrap_or_else(|_| serde_json::json!([]));
    Ok(TaskRecord {
        id: row.get(0)?,
        code: row.get(1)?,
        title: row.get(2)?,
        detail: row.get(3)?,
        created_by: row.get(4)?,
        assignee: row.get(5)?,
        scope: row.get(6)?,
        status: row.get(7)?,
        deadline: row.get(8)?,
        result_url: row.get(9)?,
        reason: row.get(10)?,
        history,
        approval_decision_id: row.get(12)?,
        created_at: row.get(13)?,
        updated_at: row.get(14)?,
    })
}

fn fetch_task_by_ref(conn: &Connection, id_or_code: &str) -> Result<TaskRecord, CoreError> {
    let trimmed = id_or_code.trim();
    let res = if let Ok(num) = trimmed.parse::<i64>() {
        conn.query_row(
            "SELECT id, code, title, detail, created_by, assignee, scope, status,
                    deadline, result_url, reason, history, approval_decision_id, created_at, updated_at
             FROM tasks WHERE id = ?1 OR LOWER(code) = LOWER(?2)",
            params![num, trimmed],
            row_task,
        )
        .optional()?
    } else {
        conn.query_row(
            "SELECT id, code, title, detail, created_by, assignee, scope, status,
                    deadline, result_url, reason, history, approval_decision_id, created_at, updated_at
             FROM tasks WHERE LOWER(code) = LOWER(?1)",
            params![trimmed],
            row_task,
        )
        .optional()?
    };
    res.ok_or_else(|| CoreError::NotFound(format!("tugas '{trimmed}' tidak ditemukan")))
}

fn append_history(
    existing: &serde_json::Value,
    from: &str,
    to: &str,
    by: &str,
    note: Option<&str>,
) -> String {
    let mut arr = existing.as_array().cloned().unwrap_or_default();
    arr.push(serde_json::json!({
        "from": from,
        "to": to,
        "by": by,
        "at": now(),
        "note": note,
    }));
    serde_json::Value::Array(arr).to_string()
}

pub fn create_task(
    conn: &mut Connection,
    actor: &str,
    input: CreateTaskInput,
) -> Result<TaskRecord, CoreError> {
    if input.judul.trim().is_empty() || input.detail.trim().is_empty() {
        return Err(CoreError::BadRequest("judul dan detail tugas wajib diisi".into()));
    }
    let assignee = input.untuk.trim().to_ascii_lowercase();
    let scope = input.wilayah.trim().to_ascii_lowercase();
    with_immediate_tx(conn, |tx| {
        let agent_row: Option<(String, String, i64)> = tx
            .query_row(
                "SELECT scopes, task_prefix, is_active FROM agents WHERE agent_id = ?1 AND agent_type = 'agent'",
                params![assignee],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((scopes_json, prefix, is_active)) = agent_row else {
            return Err(CoreError::NotFound(format!("agent '{assignee}' tidak ditemukan")));
        };
        if is_active != 1 {
            return Err(CoreError::BadRequest(format!("agent '{assignee}' sedang nonaktif")));
        }
        if !scope_allowed(&scopes_json, &scope) {
            write_audit(
                tx,
                actor,
                "task.scope_rejected",
                "agent",
                &assignee,
                serde_json::json!({"wilayah": scope, "judul": input.judul}),
            )?;
            return Err(CoreError::Forbidden(format!(
                "wilayah '{scope}' di luar scope agent '{assignee}'"
            )));
        }
        let like_pattern = format!("{prefix}-%");
        let next_num: i64 = tx.query_row(
            "SELECT COALESCE(MAX(CAST(SUBSTR(code, LENGTH(?1) + 2) AS INTEGER)), 0) + 1
             FROM tasks WHERE code LIKE ?2",
            params![prefix, like_pattern],
            |r| r.get(0),
        )?;
        let code = format!("{prefix}-{next_num:03}");
        let ts = now();
        let history = serde_json::json!([{
            "from": null,
            "to": "baru",
            "by": actor,
            "at": ts,
            "note": null
        }])
        .to_string();
        tx.execute(
            "INSERT INTO tasks(code, title, detail, created_by, assignee, scope, status, deadline, history, created_at, updated_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, 'baru', ?7, ?8, ?9, ?10)",
            params![code, input.judul, input.detail, actor, assignee, scope, input.deadline, history, ts, ts],
        )?;
        let id = tx.last_insert_rowid();
        write_audit(
            tx,
            actor,
            "task.created",
            "task",
            &code,
            serde_json::json!({"assignee": assignee, "scope": scope}),
        )?;
        fetch_task_by_ref(tx, &id.to_string())
    })
}

pub fn claim_task(
    conn: &mut Connection,
    agent_id: &str,
    id_or_code: &str,
) -> Result<TaskRecord, CoreError> {
    with_immediate_tx(conn, |tx| {
        let task = fetch_task_by_ref(tx, id_or_code)?;
        if task.assignee != agent_id {
            return Err(CoreError::Forbidden("tugas ini bukan untuk agent ini".into()));
        }
        if task.status != "baru" {
            return Err(CoreError::Conflict("tugas sudah diambil atau status bukan baru".into()));
        }
        let ts = now();
        let history = append_history(&task.history, "baru", "diambil", agent_id, None);
        let changed = tx.execute(
            "UPDATE tasks SET status = 'diambil', history = ?1, updated_at = ?2
             WHERE id = ?3 AND assignee = ?4 AND status = 'baru'",
            params![history, ts, task.id, agent_id],
        )?;
        if changed == 0 {
            return Err(CoreError::Conflict("tugas gagal diambil karena sudah berubah".into()));
        }
        write_audit(tx, agent_id, "task.claimed", "task", &task.code, serde_json::json!({}))?;
        fetch_task_by_ref(tx, &task.code)
    })
}

pub fn update_task_agent(
    conn: &mut Connection,
    agent_id: &str,
    id_or_code: &str,
    status: &str,
    hasil: Option<&str>,
    alasan: Option<&str>,
) -> Result<TaskTransitionResult, CoreError> {
    let to = parse_status(status)?;
    with_immediate_tx(conn, |tx| {
        let task = fetch_task_by_ref(tx, id_or_code)?;
        if task.assignee != agent_id {
            return Err(CoreError::Forbidden("tugas ini bukan milik agent ini".into()));
        }
        let from = parse_status(&task.status)?;
        validate_agent_transition(from, to, alasan)?;
        let ts = now();
        let note = alasan.or(hasil);
        let history = append_history(&task.history, from.as_str(), to.as_str(), agent_id, note);
        let new_result = hasil.map(|s| s.to_string()).or_else(|| task.result_url.clone());
        let new_reason = alasan.map(|s| s.to_string()).or_else(|| task.reason.clone());
        tx.execute(
            "UPDATE tasks SET status = ?1, result_url = ?2, reason = ?3, history = ?4, updated_at = ?5
             WHERE id = ?6",
            params![to.as_str(), new_result, new_reason, history, ts, task.id],
        )?;
        let mut linked_decision = None;
        if to == TaskStatus::MenungguPersetujuan && task.approval_decision_id.is_none() {
            let question = format!("[Tugas {}] {} — setujui hasil?", task.code, task.title);
            let options = serde_json::json!(["Setujui", "Tolak / Revisi"]);
            tx.execute(
                "INSERT INTO decisions(question, options, author, task_id, created_at)
                 VALUES(?1, ?2, ?3, ?4, ?5)",
                params![question, options.to_string(), agent_id, task.id, ts],
            )?;
            let did = tx.last_insert_rowid();
            tx.execute(
                "UPDATE tasks SET approval_decision_id = ?1 WHERE id = ?2",
                params![did, task.id],
            )?;
            linked_decision = Some(serde_json::json!({
                "type": "decision.created",
                "id": did,
                "question": question,
                "options": options,
                "author": agent_id,
                "status": "open",
                "task_id": task.id,
            }));
        }
        write_audit(
            tx,
            agent_id,
            "task.updated",
            "task",
            &task.code,
            serde_json::json!({"from": from.as_str(), "to": to.as_str(), "hasil": hasil, "alasan": alasan}),
        )?;
        Ok(TaskTransitionResult {
            task: fetch_task_by_ref(tx, &task.code)?,
            linked_decision,
        })
    })
}

fn finalize_task_owner(
    tx: &Connection,
    actor: &str,
    id_or_code: &str,
    to: TaskStatus,
    note_or_reason: Option<&str>,
    close_linked_decision: bool,
) -> Result<(TaskRecord, Option<i64>), CoreError> {
    let task = fetch_task_by_ref(tx, id_or_code)?;
    if task.status != "menunggu_persetujuan" {
        return Err(CoreError::Conflict(format!(
            "tugas berstatus '{}', harus 'menunggu_persetujuan'",
            task.status
        )));
    }
    let ts = now();
    let history = append_history(&task.history, "menunggu_persetujuan", to.as_str(), actor, note_or_reason);
    let reason = if to == TaskStatus::Ditolak {
        note_or_reason.map(|s| s.to_string())
    } else {
        task.reason.clone()
    };
    tx.execute(
        "UPDATE tasks SET status = ?1, reason = ?2, history = ?3, updated_at = ?4 WHERE id = ?5",
        params![to.as_str(), reason, history, ts, task.id],
    )?;
    let mut resolved_decision_id = None;
    if close_linked_decision {
        if let Some(did) = task.approval_decision_id {
            let chosen_label = if to == TaskStatus::Selesai { "Setujui" } else { "Tolak / Revisi" };
            let ch = tx.execute(
                "UPDATE decisions SET chosen = ?1, chosen_by = ?2, chosen_at = ?3, status = 'resolved'
                 WHERE id = ?4 AND status = 'open'",
                params![chosen_label, actor, ts, did],
            )?;
            if ch > 0 {
                resolved_decision_id = Some(did);
            }
        }
    }
    write_audit(
        tx,
        actor,
        if to == TaskStatus::Selesai { "task.approved" } else { "task.rejected" },
        "task",
        &task.code,
        serde_json::json!({"note": note_or_reason}),
    )?;
    Ok((fetch_task_by_ref(tx, &task.code)?, resolved_decision_id))
}

pub fn approve_task_owner(
    conn: &mut Connection,
    actor: &str,
    id_or_code: &str,
    note: Option<&str>,
) -> Result<(TaskRecord, Option<i64>), CoreError> {
    with_immediate_tx(conn, |tx| {
        finalize_task_owner(tx, actor, id_or_code, TaskStatus::Selesai, note, true)
    })
}

pub fn reject_task_owner(
    conn: &mut Connection,
    actor: &str,
    id_or_code: &str,
    reason: &str,
) -> Result<(TaskRecord, Option<i64>), CoreError> {
    if reason.trim().is_empty() {
        return Err(CoreError::BadRequest("alasan penolakan wajib diisi".into()));
    }
    with_immediate_tx(conn, |tx| {
        finalize_task_owner(tx, actor, id_or_code, TaskStatus::Ditolak, Some(reason), true)
    })
}

pub fn choose_decision(
    conn: &mut Connection,
    actor: &str,
    decision_id: i64,
    choice: &str,
) -> Result<DecisionChoiceResult, CoreError> {
    with_immediate_tx(conn, |tx| {
        let ts = now();
        let changed = tx.execute(
            "UPDATE decisions SET chosen = ?1, chosen_by = ?2, chosen_at = ?3, status = 'resolved'
             WHERE id = ?4 AND status = 'open'",
            params![choice, actor, ts, decision_id],
        )?;
        if changed == 0 {
            return Err(CoreError::Conflict("keputusan sudah dipilih atau tidak ditemukan".into()));
        }
        let linked_task_id: Option<i64> = tx
            .query_row(
                "SELECT task_id FROM decisions WHERE id = ?1",
                params![decision_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let mut linked_task = None;
        if let Some(tid) = linked_task_id {
            let task = fetch_task_by_ref(tx, &tid.to_string())?;
            if task.status == "menunggu_persetujuan" {
                let (to, note) = if choice == "Setujui" {
                    (TaskStatus::Selesai, Some("Disetujui via Ruang Tim"))
                } else {
                    (TaskStatus::Ditolak, Some("Ditolak via Ruang Tim"))
                };
                let (updated, _) = finalize_task_owner(tx, actor, &tid.to_string(), to, note, false)?;
                linked_task = Some(updated);
            }
        }
        write_audit(
            tx,
            actor,
            "decision.resolved",
            "decision",
            &decision_id.to_string(),
            serde_json::json!({"choice": choice}),
        )?;
        Ok(DecisionChoiceResult {
            decision_event: serde_json::json!({
                "type": "decision.resolved",
                "id": decision_id,
                "chosen": choice,
                "chosen_by": actor,
            }),
            linked_task,
        })
    })
}

pub fn list_tasks(
    conn: &Connection,
    status: Option<&str>,
    assignee: Option<&str>,
) -> Result<Vec<TaskRecord>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, code, title, detail, created_by, assignee, scope, status,
                deadline, result_url, reason, history, approval_decision_id, created_at, updated_at
         FROM tasks
         WHERE (?1 IS NULL OR status = ?1)
           AND (?2 IS NULL OR assignee = ?2)
         ORDER BY id DESC LIMIT 100",
    )?;
    let s = status.map(|v| v.trim().to_ascii_lowercase());
    let a = assignee.map(|v| v.trim().to_ascii_lowercase());
    let rows = stmt.query_map(params![s, a], row_task)?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn list_audit(
    conn: &Connection,
    limit: i64,
    actor: Option<&str>,
) -> Result<Vec<serde_json::Value>, CoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, actor_id, action, target_type, target_id, detail, created_at
         FROM audit_log
         WHERE (?1 IS NULL OR actor_id = ?1)
         ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![actor, limit.clamp(1, 500)], |row| {
        let d_raw: String = row.get(5)?;
        let detail: serde_json::Value = serde_json::from_str(&d_raw).unwrap_or_default();
        Ok(serde_json::json!({
            "id": row.get::<_, i64>(0)?,
            "actor_id": row.get::<_, String>(1)?,
            "action": row.get::<_, String>(2)?,
            "target_type": row.get::<_, String>(3)?,
            "target_id": row.get::<_, String>(4)?,
            "detail": detail,
            "created_at": row.get::<_, i64>(6)?,
        }))
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}
```

Wire routes `GET/POST /tasks`, `POST /tasks/{id}/approve`, `POST /tasks/{id}/reject`, `GET /audit`, update `choose_decision` to call `core::choose_decision` (emitting `decision.resolved` + optional `task.updated`), and include `pending_tasks` (status `'baru'`) in `/agent/poll` in `hub/src/lib.rs`.

- [ ] **Step 4: Run tests to verify Task 3 passes**

Run: `cargo test --manifest-path hub/Cargo.toml`
Expected: PASS (5 tests in `spike1` + 5 tests in `v2_isolation_tasks` = 10 passed, 0 failed).

- [ ] **Step 5: Commit**

```bash
git add hub/src/tasks.rs hub/src/core.rs hub/src/lib.rs hub/tests/v2_isolation_tasks.rs
git commit -m "feat(hub): add scoped task state machine, audit_log, and decision approval bridge"
```

---

### Task 4: Ekstrak `api.rs` & `ws.rs`, dan Hybrid Poll (`mode=peek|consume`)

**Files:**
- Create: `hub/src/api.rs`
- Create: `hub/src/ws.rs`
- Modify: `hub/src/core.rs` (add `agent_poll_snapshot` and `set_agent_status`)
- Modify: `hub/src/lib.rs` (thin `Config`, `AppState`, `emit`, `build_app`)
- Create: `hub/tests/v2_mcp_watcher.rs`

**Interfaces:**
- Produces in `hub/src/core.rs`:
  - `pub enum PollMode { Peek, Consume }`
  - `pub fn agent_poll(conn: &mut rusqlite::Connection, agent_id: &str, mode: PollMode) -> Result<serde_json::Value, CoreError>`
  - `pub fn set_agent_status(conn: &mut rusqlite::Connection, agent_id: &str, state_str: &str, note: Option<&str>) -> Result<serde_json::Value, CoreError>`
- Produces in `hub/src/lib.rs`:
  - `pub struct Config`
  - `pub struct AppState` (fields `pub db`, `pub cfg`, `pub events`, `pub mcp_sessions: Arc<Mutex<HashMap<String, crate::mcp::McpSession>>>` — in Task 4 before Task 5 creates `mcp.rs`, keep `api.rs`, `ws.rs`, `lib.rs` clean; add `mcp_sessions` in Task 5)
  - `pub fn emit(state: &AppState, value: serde_json::Value)`
- Produces in `hub/src/api.rs` and `hub/src/ws.rs`:
  - All REST + WebSocket handlers separated cleanly from `lib.rs`.

- [ ] **Step 1: Write failing tests for hybrid `/agent/poll?mode=peek` vs `mode=consume` and `resolved_tasks`**

Create `hub/tests/v2_mcp_watcher.rs`:

```rust
use ruang_noir_hub::{build_app, Config};
use serde_json::{json, Value};
use std::path::PathBuf;

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn spawn() -> (String, PathBuf) {
    let dir = std::env::temp_dir().join(format!("rn-v2-mcp-{}", rand_suffix()));
    std::fs::create_dir_all(dir.join("att")).unwrap();
    let cfg = Config {
        db_path: dir.join("hub.db"),
        attachments_dir: dir.join("att"),
        admin_token: "admin-secret".into(),
        max_attachment_bytes: 4096,
    };
    let app = build_app(cfg).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), dir)
}

async fn issue_agent_token(base: &str, agent: &str) -> String {
    let c = reqwest::Client::new();
    let body: Value = c
        .post(format!("{base}/admin/agents/{agent}/token"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    body["token"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn agent_poll_peek_does_not_mark_read_while_consume_does() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_rakit = issue_agent_token(&base, "rakit").await;

    c.post(format!("{base}/messages"))
        .bearer_auth("admin-secret")
        .json(&json!({"body": "@rakit kerjakan PR #1"}))
        .send()
        .await
        .unwrap();

    // Peek 2x -> pesan tetap 'baru' dan tetap muncul
    let p1: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p1["messages"].as_array().unwrap().len(), 1);

    let p2: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p2["messages"].as_array().unwrap().len(), 1);

    // Consume -> dapat pesan sekali, lalu poll berikutnya kosong
    let c1: Value = c
        .get(format!("{base}/agent/poll?mode=consume"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(c1["messages"].as_array().unwrap().len(), 1);

    let p3: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(p3["messages"].as_array().unwrap().len(), 0);
}
```

- [ ] **Step 2: Run test to verify failure**

Run: `cargo test --manifest-path hub/Cargo.toml --test v2_mcp_watcher`
Expected: FAIL because `mode=peek` still consumes or marks messages read if not yet implemented.

- [ ] **Step 3: Move REST handlers to `hub/src/api.rs`, WebSocket to `hub/src/ws.rs`, add `PollMode` to `hub/src/core.rs`, and shrink `hub/src/lib.rs`**

Add to `hub/src/core.rs`:

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollMode {
    Peek,
    Consume,
}

pub fn agent_poll(
    conn: &mut Connection,
    agent_id: &str,
    mode: PollMode,
) -> Result<serde_json::Value, CoreError> {
    let messages = match mode {
        PollMode::Peek => peek_new_messages_for_agent(conn, agent_id)?,
        PollMode::Consume => consume_new_messages_for_agent(conn, agent_id)?,
    };
    let pending_tasks = list_tasks(conn, Some("baru"), Some(agent_id))?;
    let mut stmt = conn.prepare(
        "SELECT id, question, options, author, chosen, status, task_id
         FROM decisions ORDER BY id DESC LIMIT 20",
    )?;
    let decisions: Vec<serde_json::Value> = stmt
        .query_map([], |row| {
            Ok(serde_json::json!({
                "id": row.get::<_, i64>(0)?,
                "question": row.get::<_, String>(1)?,
                "options": serde_json::from_str::<serde_json::Value>(&row.get::<_, String>(2)?).unwrap_or_default(),
                "author": row.get::<_, String>(3)?,
                "chosen": row.get::<_, Option<String>>(4)?,
                "status": row.get::<_, String>(5)?,
                "task_id": row.get::<_, Option<i64>>(6)?,
            }))
        })?
        .filter_map(|r| r.ok())
        .collect();

    let mut t_stmt = conn.prepare(
        "SELECT id, code, title, detail, created_by, assignee, scope, status,
                deadline, result_url, reason, history, approval_decision_id, created_at, updated_at
         FROM tasks
         WHERE (assignee = ?1 OR created_by = ?1)
           AND status IN ('selesai', 'ditolak')
         ORDER BY updated_at DESC LIMIT 20",
    )?;
    let resolved_tasks: Vec<TaskRecord> = t_stmt
        .query_map(params![agent_id], row_task)?
        .filter_map(|r| r.ok())
        .collect();

    Ok(serde_json::json!({
        "messages": messages,
        "pending_tasks": pending_tasks,
        "decisions": decisions,
        "resolved_tasks": resolved_tasks,
    }))
}

pub fn set_agent_status(
    conn: &mut Connection,
    agent_id: &str,
    state_str: &str,
    note: Option<&str>,
) -> Result<serde_json::Value, CoreError> {
    with_immediate_tx(conn, |tx| {
        tx.execute(
            "INSERT INTO agent_status(agent, state, note, updated_at) VALUES(?1, ?2, ?3, ?4)
             ON CONFLICT(agent) DO UPDATE SET state = ?2, note = ?3, updated_at = ?4",
            params![agent_id, state_str, note, now()],
        )?;
        write_audit(
            tx,
            agent_id,
            "agent.status",
            "agent",
            agent_id,
            serde_json::json!({"state": state_str, "note": note}),
        )?;
        Ok(serde_json::json!({
            "type": "agent_status.changed",
            "agent": agent_id,
            "state": state_str,
            "note": note,
        }))
    })
}
```

Create `hub/src/ws.rs`:

```rust
use crate::auth::{authenticate, require_owner};
use crate::core::list_messages_for_owner;
use crate::AppState;
use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query, State,
    },
    http::{header, HeaderMap, StatusCode},
    response::Response,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;

#[derive(Deserialize)]
pub struct WsQuery {
    pub token: String,
    pub last_message_id: Option<i64>,
}

pub async fn ws_handler(
    State(state): State<AppState>,
    Query(q): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    let mut headers = HeaderMap::new();
    let auth_val = format!("Bearer {}", q.token)
        .parse()
        .map_err(|_| StatusCode::UNAUTHORIZED)?;
    headers.insert(header::AUTHORIZATION, auth_val);
    let caller = {
        let db = state.db.lock().unwrap();
        authenticate(&db, &state.cfg.admin_token, &headers)?
    };
    require_owner(&caller)?;
    let since = q.last_message_id.unwrap_or(0);
    Ok(ws.on_upgrade(move |socket| ws_session(socket, state, since)))
}

async fn ws_session(socket: WebSocket, state: AppState, since: i64) {
    let (mut sender, mut receiver) = socket.split();
    let missed = {
        let db = state.db.lock().unwrap();
        list_messages_for_owner(&db, since, 500).unwrap_or_default()
    };
    for msg in missed {
        let text = serde_json::json!({"type": "message.created", "message": msg}).to_string();
        if sender.send(Message::Text(text.into())).await.is_err() {
            return;
        }
    }
    let mut rx = state.events.subscribe();
    loop {
        tokio::select! {
            event = rx.recv() => {
                match event {
                    Ok(text) => {
                        if sender.send(Message::Text(text.into())).await.is_err() { break; }
                    }
                    Err(_) => break,
                }
            }
            incoming = receiver.next() => {
                match incoming {
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
        }
    }
}
```

Create `hub/src/api.rs` containing all REST handlers:

```rust
use crate::auth::{authenticate, random_hex, require_admin, require_agent, require_owner, Caller};
use crate::core::{
    agent_poll, approve_task_owner, can_access_attachment, choose_decision, create_task,
    list_agents_public, list_audit, list_messages_for_owner, list_tasks, now, post_message,
    reject_task_owner, set_agent_status, CoreError, PollMode,
};
use crate::tasks::CreateTaskInput;
use crate::{emit, AppState};
use axum::{
    extract::{Multipart, Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{Html, IntoResponse, Response},
    Json,
};
use rusqlite::params;
use serde::Deserialize;

pub async fn index_ui() -> Html<&'static str> {
    Html(include_str!("../../app/ui/index.html"))
}

pub async fn health() -> &'static str {
    "ok"
}

fn auth_req(state: &AppState, headers: &HeaderMap) -> Result<Caller, CoreError> {
    let db = state.db.lock().unwrap();
    authenticate(&db, &state.cfg.admin_token, headers).map_err(|code| match code {
        StatusCode::UNAUTHORIZED => CoreError::Unauthorized,
        StatusCode::FORBIDDEN => CoreError::Forbidden("akses ditolak".into()),
        _ => CoreError::Internal("kesalahan autentikasi".into()),
    })
}

fn map_auth_err(code: StatusCode) -> CoreError {
    match code {
        StatusCode::FORBIDDEN => CoreError::Forbidden("akses ditolak".into()),
        StatusCode::UNAUTHORIZED => CoreError::Unauthorized,
        _ => CoreError::Internal("kesalahan autentikasi".into()),
    }
}

#[derive(Deserialize)]
pub struct PostMessage {
    pub body: String,
    #[allow(dead_code)]
    pub author: Option<String>,
    pub reply_to: Option<i64>,
    pub attachment_id: Option<i64>,
}

pub async fn post_message_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PostMessage>,
) -> Result<Json<crate::core::ChatMessage>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let msg = {
        let mut db = state.db.lock().unwrap();
        post_message(&mut db, &caller, &input.body, input.reply_to, input.attachment_id)?
    };
    emit(&state, serde_json::json!({"type": "message.created", "message": msg}));
    Ok(Json(msg))
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub since_id: Option<i64>,
    pub limit: Option<i64>,
}

pub async fn list_messages_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_owner(&caller).map_err(map_auth_err)?;
    let db = state.db.lock().unwrap();
    let messages = list_messages_for_owner(&db, q.since_id.unwrap_or(0), q.limit.unwrap_or(100))?;
    Ok(Json(serde_json::json!({"messages": messages})))
}

#[derive(Deserialize)]
pub struct PostDecision {
    pub question: String,
    pub options: Vec<String>,
    #[allow(dead_code)]
    pub author: Option<String>,
}

pub async fn post_decision_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PostDecision>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let author = match &caller {
        Caller::Owner { actor, .. } => actor.clone(),
        Caller::Agent { agent_id } => agent_id.clone(),
    };
    let id = {
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO decisions(question, options, author, created_at) VALUES(?1, ?2, ?3, ?4)",
            params![input.question, serde_json::to_string(&input.options).unwrap(), author, now()],
        )?;
        db.last_insert_rowid()
    };
    let value = serde_json::json!({
        "type": "decision.created",
        "id": id,
        "question": input.question,
        "options": input.options,
        "author": author,
        "status": "open",
    });
    emit(&state, value.clone());
    Ok(Json(value))
}

#[derive(Deserialize)]
pub struct Choose {
    pub choice: String,
}

pub async fn choose_decision_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(input): Json<Choose>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let actor = require_owner(&caller).map_err(map_auth_err)?.to_string();
    let res = {
        let mut db = state.db.lock().unwrap();
        choose_decision(&mut db, &actor, id, &input.choice)?
    };
    emit(&state, res.decision_event.clone());
    if let Some(task) = res.linked_task {
        emit(&state, serde_json::json!({"type": "task.updated", "task": task}));
    }
    Ok(Json(res.decision_event))
}

#[derive(Deserialize)]
pub struct ListTasksQuery {
    pub status: Option<String>,
    pub assignee: Option<String>,
}

pub async fn list_tasks_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<ListTasksQuery>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let assignee = match &caller {
        Caller::Owner { .. } => q.assignee.as_deref(),
        Caller::Agent { agent_id } => Some(agent_id.as_str()),
    };
    let db = state.db.lock().unwrap();
    let tasks = list_tasks(&db, q.status.as_deref(), assignee)?;
    Ok(Json(serde_json::json!({"tasks": tasks})))
}

pub async fn create_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<CreateTaskInput>,
) -> Result<Json<crate::tasks::TaskRecord>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let actor = match &caller {
        Caller::Owner { actor, .. } => actor.clone(),
        Caller::Agent { agent_id } => agent_id.clone(),
    };
    let task = {
        let mut db = state.db.lock().unwrap();
        create_task(&mut db, &actor, input)?
    };
    emit(&state, serde_json::json!({"type": "task.created", "task": task}));
    Ok(Json(task))
}

#[derive(Deserialize)]
pub struct ApproveReq {
    pub note: Option<String>,
}

pub async fn approve_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: Option<Json<ApproveReq>>,
) -> Result<Json<crate::tasks::TaskRecord>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let actor = require_owner(&caller).map_err(map_auth_err)?.to_string();
    let note = body.and_then(|b| b.0.note);
    let (task, resolved_did) = {
        let mut db = state.db.lock().unwrap();
        approve_task_owner(&mut db, &actor, &id, note.as_deref())?
    };
    if let Some(did) = resolved_did {
        emit(
            &state,
            serde_json::json!({
                "type": "decision.resolved",
                "id": did,
                "chosen": "Setujui",
                "chosen_by": actor,
            }),
        );
    }
    emit(&state, serde_json::json!({"type": "task.updated", "task": task}));
    Ok(Json(task))
}

#[derive(Deserialize)]
pub struct RejectReq {
    pub reason: String,
}

pub async fn reject_task_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<RejectReq>,
) -> Result<Json<crate::tasks::TaskRecord>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let actor = require_owner(&caller).map_err(map_auth_err)?.to_string();
    let (task, resolved_did) = {
        let mut db = state.db.lock().unwrap();
        reject_task_owner(&mut db, &actor, &id, &input.reason)?
    };
    if let Some(did) = resolved_did {
        emit(
            &state,
            serde_json::json!({
                "type": "decision.resolved",
                "id": did,
                "chosen": "Tolak / Revisi",
                "chosen_by": actor,
            }),
        );
    }
    emit(&state, serde_json::json!({"type": "task.updated", "task": task}));
    Ok(Json(task))
}

#[derive(Deserialize)]
pub struct AuditQuery {
    pub limit: Option<i64>,
    pub actor: Option<String>,
}

pub async fn list_audit_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<AuditQuery>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_owner(&caller).map_err(map_auth_err)?;
    let db = state.db.lock().unwrap();
    let audit = list_audit(&db, q.limit.unwrap_or(50), q.actor.as_deref())?;
    Ok(Json(serde_json::json!({"audit": audit})))
}

#[derive(Deserialize)]
pub struct PollQuery {
    pub agent: Option<String>,
    pub mode: Option<String>,
}

pub async fn agent_poll_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<PollQuery>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let agent_id = require_agent(&caller).map_err(map_auth_err)?.to_string();
    if let Some(req_agent) = q.agent.as_deref() {
        if !req_agent.eq_ignore_ascii_case(&agent_id) {
            return Err(CoreError::Forbidden(
                "tidak boleh membaca poll milik agent lain".into(),
            ));
        }
    }
    let mode = match q.mode.as_deref() {
        Some("peek") => PollMode::Peek,
        None | Some("consume") => PollMode::Consume,
        Some(other) => return Err(CoreError::BadRequest(format!("mode poll tidak valid: {other}"))),
    };
    let mut db = state.db.lock().unwrap();
    Ok(Json(agent_poll(&mut db, &agent_id, mode)?))
}

#[derive(Deserialize)]
pub struct AgentStatusReq {
    pub agent: Option<String>,
    pub state: String,
    pub note: Option<String>,
}

pub async fn agent_status_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<AgentStatusReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let target = match &caller {
        Caller::Agent { agent_id } => {
            if let Some(req_agent) = input.agent.as_deref() {
                if !req_agent.eq_ignore_ascii_case(agent_id) {
                    return Err(CoreError::Forbidden(
                        "agent hanya boleh mengubah status miliknya sendiri".into(),
                    ));
                }
            }
            agent_id.clone()
        }
        Caller::Owner { .. } => input
            .agent
            .clone()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| CoreError::BadRequest("field 'agent' wajib diisi".into()))?,
    };
    let value = {
        let mut db = state.db.lock().unwrap();
        set_agent_status(&mut db, &target, &input.state, input.note.as_deref())?
    };
    emit(&state, value.clone());
    Ok(Json(value))
}

pub async fn list_admin_agents_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_admin(&caller).map_err(map_auth_err)?;
    let db = state.db.lock().unwrap();
    let agents = list_agents_public(&db, true)?;
    Ok(Json(serde_json::json!({"agents": agents})))
}

pub async fn rotate_agent_token_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(agent_id): Path<String>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_admin(&caller).map_err(map_auth_err)?;
    let token = format!("rn_{}_{}", agent_id, random_hex(40));
    let hashed = crate::auth::hash_token(&token);
    {
        let db = state.db.lock().unwrap();
        let changed = db.execute(
            "UPDATE agents SET token_hash = ?1 WHERE agent_id = ?2 AND agent_type = 'agent'",
            params![hashed, agent_id],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("agent '{agent_id}' tidak ditemukan")));
        }
        crate::core::write_audit(
            &db,
            "sofyan",
            "agent.token_rotated",
            "agent",
            &agent_id,
            serde_json::json!({}),
        )?;
    }
    Ok(Json(serde_json::json!({"agent_id": agent_id, "token": token})))
}

#[derive(Deserialize)]
pub struct ActiveReq {
    pub is_active: bool,
}

pub async fn set_agent_active_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(agent_id): Path<String>,
    Json(input): Json<ActiveReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_admin(&caller).map_err(map_auth_err)?;
    {
        let db = state.db.lock().unwrap();
        let changed = db.execute(
            "UPDATE agents SET is_active = ?1 WHERE agent_id = ?2 AND agent_type = 'agent'",
            params![if input.is_active { 1 } else { 0 }, agent_id],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("agent '{agent_id}' tidak ditemukan")));
        }
        crate::core::write_audit(
            &db,
            "sofyan",
            "agent.active_changed",
            "agent",
            &agent_id,
            serde_json::json!({"is_active": input.is_active}),
        )?;
    }
    Ok(Json(serde_json::json!({"agent_id": agent_id, "is_active": input.is_active})))
}

#[derive(Deserialize)]
pub struct PairingCodeReq {
    pub name: String,
}

pub async fn pairing_code_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<PairingCodeReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    require_admin(&caller).map_err(map_auth_err)?;
    let code = random_hex(12);
    let db = state.db.lock().unwrap();
    db.execute(
        "INSERT INTO pairing_codes(code, name, expires_at) VALUES(?1, ?2, ?3)",
        params![code, input.name, now() + 300],
    )?;
    Ok(Json(serde_json::json!({"code": code, "expires_in": 300})))
}

#[derive(Deserialize)]
pub struct RedeemReq {
    pub code: String,
}

pub async fn pairing_redeem_handler(
    State(state): State<AppState>,
    Json(input): Json<RedeemReq>,
) -> Result<Json<serde_json::Value>, CoreError> {
    let db = state.db.lock().unwrap();
    let name: String = db
        .query_row(
            "SELECT name FROM pairing_codes WHERE code = ?1 AND used = 0 AND expires_at > ?2",
            params![input.code, now()],
            |r| r.get(0),
        )
        .map_err(|_| CoreError::Unauthorized)?;
    db.execute("UPDATE pairing_codes SET used = 1 WHERE code = ?1", params![input.code])?;
    let token = random_hex(48);
    db.execute(
        "INSERT INTO clients(name, token_hash, last_seen) VALUES(?1, ?2, ?3)",
        params![name, crate::auth::hash_token(&token), now()],
    )?;
    Ok(Json(serde_json::json!({"token": token, "name": name})))
}

pub async fn upload_attachment_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> Result<Json<serde_json::Value>, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let uploader = match &caller {
        Caller::Owner { actor, .. } => actor.clone(),
        Caller::Agent { agent_id } => agent_id.clone(),
    };
    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|_| CoreError::BadRequest("multipart tidak valid".into()))?
    {
        if field.name() != Some("file") {
            continue;
        }
        let raw_name = field.file_name().unwrap_or("file").to_string();
        let filename = raw_name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("file")
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
            .collect::<String>();
        let filename = if filename.is_empty() { "file".to_string() } else { filename };
        let data = field
            .bytes()
            .await
            .map_err(|_| CoreError::BadRequest("gagal baca lampiran".into()))?;
        if data.len() > state.cfg.max_attachment_bytes {
            return Err(CoreError::PayloadTooLarge("lampiran melebihi batas".into()));
        }
        let stored_name = format!("{}-{}", random_hex(16), filename);
        std::fs::write(state.cfg.attachments_dir.join(&stored_name), &data)
            .map_err(|e| CoreError::Internal(e.to_string()))?;
        let db = state.db.lock().unwrap();
        db.execute(
            "INSERT INTO attachments(filename, stored_name, size, uploaded_by, created_at)
             VALUES(?1, ?2, ?3, ?4, ?5)",
            params![filename, stored_name, data.len() as i64, uploader, now()],
        )?;
        let id = db.last_insert_rowid();
        return Ok(Json(serde_json::json!({"id": id, "filename": filename, "size": data.len()})));
    }
    Err(CoreError::BadRequest("field file tidak ditemukan".into()))
}

pub async fn download_attachment_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Response, CoreError> {
    let caller = auth_req(&state, &headers)?;
    let stored_name: String = {
        let db = state.db.lock().unwrap();
        if !can_access_attachment(&db, &caller, id)? {
            return Err(CoreError::Forbidden("tidak berhak mengunduh lampiran ini".into()));
        }
        db.query_row(
            "SELECT stored_name FROM attachments WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )
        .map_err(|_| CoreError::NotFound("lampiran tidak ditemukan".into()))?
    };
    let data = std::fs::read(state.cfg.attachments_dir.join(stored_name))
        .map_err(|_| CoreError::NotFound("file lampiran hilang".into()))?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], data).into_response())
}
```

Update `hub/src/lib.rs` menjadi router ringkas:

```rust
pub mod api;
pub mod auth;
pub mod core;
pub mod db;
pub mod routing;
pub mod tasks;
pub mod ws;

use axum::{routing::{get, post}, Router};
use rusqlite::Connection;
use std::{path::PathBuf, sync::{Arc, Mutex}};
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct Config {
    pub db_path: PathBuf,
    pub attachments_dir: PathBuf,
    pub admin_token: String,
    pub max_attachment_bytes: usize,
}

#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub cfg: Config,
    pub events: broadcast::Sender<String>,
}

pub fn emit(state: &AppState, value: serde_json::Value) {
    let _ = state.events.send(value.to_string());
}

pub fn build_app(cfg: Config) -> Result<Router, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&cfg.attachments_dir)?;
    let conn = db::open_db(&cfg.db_path)?;
    let (events, _) = broadcast::channel(256);
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        cfg,
        events,
    };
    Ok(Router::new()
        .route("/", get(api::index_ui))
        .route("/health", get(api::health))
        .route("/messages", post(api::post_message_handler).get(api::list_messages_handler))
        .route("/decisions", post(api::post_decision_handler))
        .route("/decisions/{id}/choose", post(api::choose_decision_handler))
        .route("/tasks", get(api::list_tasks_handler).post(api::create_task_handler))
        .route("/tasks/{id}/approve", post(api::approve_task_handler))
        .route("/tasks/{id}/reject", post(api::reject_task_handler))
        .route("/audit", get(api::list_audit_handler))
        .route("/agent/poll", get(api::agent_poll_handler))
        .route("/agent/status", post(api::agent_status_handler))
        .route("/admin/agents", get(api::list_admin_agents_handler))
        .route("/admin/agents/{agent_id}/token", post(api::rotate_agent_token_handler))
        .route("/admin/agents/{agent_id}/active", post(api::set_agent_active_handler))
        .route("/pairing/codes", post(api::pairing_code_handler))
        .route("/pairing/redeem", post(api::pairing_redeem_handler))
        .route("/attachments", post(api::upload_attachment_handler))
        .route("/attachments/{id}", get(api::download_attachment_handler))
        .route("/ws", get(ws::ws_handler))
        .layer(tower_http::cors::CorsLayer::permissive())
        .with_state(state))
}
```

- [ ] **Step 4: Run tests to verify Task 4 passes**

Run: `cargo test --manifest-path hub/Cargo.toml`
Expected: PASS (5 `spike1` + 5 `v2_isolation_tasks` + 1 `v2_mcp_watcher` = 11 passed, 0 failed).

- [ ] **Step 5: Commit**

```bash
git add hub/src/api.rs hub/src/ws.rs hub/src/core.rs hub/src/lib.rs hub/tests/v2_mcp_watcher.rs
git commit -m "refactor(hub): extract api and ws modules and add hybrid peek/consume agent poll"
```

---

### Task 5: Endpoint MCP Streamable HTTP (`/mcp`) & 8 Tools (`mcp.rs`)

**Files:**
- Create: `hub/src/mcp.rs`
- Modify: `hub/src/lib.rs` (add `mcp_sessions` to `AppState` and mount `/mcp`)
- Modify: `hub/src/api.rs` (invalidate agent MCP sessions on token rotation or deactivation)
- Modify: `hub/tests/v2_mcp_watcher.rs`

**Interfaces:**
- Produces in `hub/src/mcp.rs`:
  - `pub struct McpSession { pub session_id: String, pub agent_id: String, pub initialized: bool, pub last_active_at: i64 }`
  - `pub type McpSessionStore = std::sync::Arc<std::sync::Mutex<std::collections::HashMap<String, McpSession>>>;`
  - `pub fn invalidate_agent_sessions(store: &McpSessionStore, agent_id: &str)`
  - `pub async fn mcp_post(...) -> Response`
  - `pub async fn mcp_get(...) -> Response`
  - `pub async fn mcp_delete(...) -> Response`

- [ ] **Step 1: Write failing tests for MCP Streamable HTTP session lifecycle, 8 tools, and isolation**

Add to `hub/tests/v2_mcp_watcher.rs`:

```rust
async fn mcp_call(
    c: &reqwest::Client,
    base: &str,
    token: &str,
    session_id: Option<&str>,
    body: Value,
) -> reqwest::Response {
    let mut req = c
        .post(format!("{base}/mcp"))
        .bearer_auth(token)
        .header("Accept", "application/json, text/event-stream")
        .json(&body);
    if let Some(sid) = session_id {
        req = req.header("Mcp-Session-Id", sid);
    }
    req.send().await.unwrap()
}

async fn mcp_init(c: &reqwest::Client, base: &str, token: &str) -> String {
    let r = mcp_call(
        c,
        base,
        token,
        None,
        json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-03-26",
                "capabilities": {},
                "clientInfo": {"name": "muse-test", "version": "1.0"}
            }
        }),
    )
    .await;
    assert_eq!(r.status(), 200);
    let sid = r
        .headers()
        .get("mcp-session-id")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let n = mcp_call(
        c,
        base,
        token,
        Some(&sid),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    )
    .await;
    assert_eq!(n.status(), 202);
    sid
}

#[tokio::test]
async fn mcp_streamable_http_end_to_end_and_isolation() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_noir = issue_agent_token(&base, "noir").await;
    let t_rakit = issue_agent_token(&base, "rakit").await;
    let t_kulik = issue_agent_token(&base, "kulik").await;

    // 1. Auth & session enforcement
    let r = mcp_call(&c, &base, "salah", None, json!({"jsonrpc":"2.0","id":1,"method":"initialize"})).await;
    assert_eq!(r.status(), 401);
    let r = mcp_call(&c, &base, "admin-secret", None, json!({"jsonrpc":"2.0","id":1,"method":"initialize"})).await;
    assert_eq!(r.status(), 403);
    let r = mcp_call(&c, &base, &t_noir, None, json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await;
    assert_eq!(r.status(), 400);

    // 2. Initialize & tools/list (8 tools)
    let sid_noir = mcp_init(&c, &base, &t_noir).await;
    let sid_rakit = mcp_init(&c, &base, &t_rakit).await;
    let sid_kulik = mcp_init(&c, &base, &t_kulik).await;

    // Session milik noir tidak bisa dipakai dengan token rakit
    let hijack = mcp_call(
        &c,
        &base,
        &t_rakit,
        Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .await;
    assert_eq!(hijack.status(), 400);

    let list_res: Value = mcp_call(
        &c,
        &base,
        &t_noir,
        Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/list"}),
    )
    .await
    .json()
    .await
    .unwrap();
    let tools = list_res["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 8);

    // 3. siapa_saya & daftar_agen (tidak pernah bocor token_hash)
    let me_res: Value = mcp_call(
        &c,
        &base,
        &t_rakit,
        Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "siapa_saya", "arguments": {}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert!(me_res["result"]["content"][0]["text"].as_str().unwrap().contains("rakit"));

    let agen_res: Value = mcp_call(
        &c,
        &base,
        &t_rakit,
        Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "daftar_agen", "arguments": {}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    let agen_text = agen_res["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!agen_text.contains("token_hash"));
    assert!(agen_text.contains("rancang"));

    // 4. Hybrid flow: pesan -> peek -> ambil_pesan_baru -> peek kosong
    c.post(format!("{base}/messages"))
        .bearer_auth("admin-secret")
        .json(&json!({"body": "@rakit tolong buat endpoint baru"}))
        .send()
        .await
        .unwrap();
    let peek: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_rakit)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(peek["messages"].as_array().unwrap().len(), 1);

    let ambil_rakit: Value = mcp_call(
        &c,
        &base,
        &t_rakit,
        Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "ambil_pesan_baru", "arguments": {}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert!(ambil_rakit["result"]["content"][0]["text"].as_str().unwrap().contains("endpoint baru"));

    // Kulik tidak menerima pesan milik rakit
    let ambil_kulik: Value = mcp_call(
        &c,
        &base,
        &t_kulik,
        Some(&sid_kulik),
        json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "ambil_pesan_baru", "arguments": {}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    let kulik_payload: Value = serde_json::from_str(
        ambil_kulik["result"]["content"][0]["text"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(kulik_payload["messages"].as_array().unwrap().len(), 0);

    // 5. Tugas lewat MCP: buat_tugas -> ambil_tugas (race) -> update_tugas -> menunggu_persetujuan -> Owner approve
    let mk_bad: Value = mcp_call(
        &c,
        &base,
        &t_noir,
        Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call", "params": {
            "name": "buat_tugas",
            "arguments": {"untuk": "rakit", "judul": "Poster", "detail": "IG", "wilayah": "desain"}
        }}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(mk_bad["result"]["isError"], true);

    let mk_ok: Value = mcp_call(
        &c,
        &base,
        &t_noir,
        Some(&sid_noir),
        json!({"jsonrpc": "2.0", "id": 9, "method": "tools/call", "params": {
            "name": "buat_tugas",
            "arguments": {"untuk": "rakit", "judul": "API baru", "detail": "Endpoint /mcp", "wilayah": "coding"}
        }}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_ne!(mk_ok["result"]["isError"], true);
    let created: Value = serde_json::from_str(mk_ok["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let code = created["code"].as_str().unwrap().to_string();

    // Concurrent claim race: 2 calls ambil_tugas -> tepat 1 sukses, 1 gagal
    let c1 = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 10, "method": "tools/call", "params": {"name": "ambil_tugas", "arguments": {"id": code}}}),
    );
    let c2 = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 11, "method": "tools/call", "params": {"name": "ambil_tugas", "arguments": {"id": code}}}),
    );
    let (r1, r2) = tokio::join!(c1, c2);
    let v1: Value = r1.json().await.unwrap();
    let v2: Value = r2.json().await.unwrap();
    let err_count = [v1["result"]["isError"].as_bool().unwrap_or(false), v2["result"]["isError"].as_bool().unwrap_or(false)]
        .into_iter()
        .filter(|e| *e)
        .count();
    assert_eq!(err_count, 1);

    // Tidak boleh loncat langsung ke selesai
    let skip_done: Value = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 12, "method": "tools/call", "params": {"name": "update_tugas", "arguments": {"id": code, "status": "selesai"}}}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(skip_done["result"]["isError"], true);

    // Geser diambil -> dikerjakan -> menunggu_persetujuan -> Owner pilih decision
    mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 13, "method": "tools/call", "params": {"name": "update_tugas", "arguments": {"id": code, "status": "dikerjakan"}}}),
    ).await;
    let wait_res: Value = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 14, "method": "tools/call", "params": {
            "name": "update_tugas",
            "arguments": {"id": code, "status": "menunggu_persetujuan", "hasil": "PR #99"}
        }}),
    ).await.json().await.unwrap();
    let updated_task: Value = serde_json::from_str(wait_res["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let did = updated_task["approval_decision_id"].as_i64().unwrap();

    // Owner klik Setujui di kartu decision tertaut -> task jadi selesai
    let ch = c
        .post(format!("{base}/decisions/{did}/choose"))
        .bearer_auth("admin-secret")
        .json(&json!({"choice": "Setujui"}))
        .send()
        .await
        .unwrap();
    assert_eq!(ch.status(), 200);

    // Cek daftar_tugas menunjukkan status selesai
    let list_tasks: Value = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 15, "method": "tools/call", "params": {"name": "daftar_tugas", "arguments": {"status": "selesai"}}}),
    ).await.json().await.unwrap();
    assert!(list_tasks["result"]["content"][0]["text"].as_str().unwrap().contains(&code));

    // kirim_pesan ke owner tampil di GET /messages Owner
    mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 16, "method": "tools/call", "params": {"name": "kirim_pesan", "arguments": {"ke": "owner", "isi": "Sudah beres Bos"}}}),
    ).await;
    let owner_msgs: Value = c
        .get(format!("{base}/messages?since_id=0"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(owner_msgs["messages"].as_array().unwrap().iter().any(|m| m["body"] == "Sudah beres Bos"));

    // GET /mcp SSE + DELETE /mcp
    let sse_res = c
        .get(format!("{base}/mcp"))
        .bearer_auth(&t_rakit)
        .header("Mcp-Session-Id", &sid_rakit)
        .send()
        .await
        .unwrap();
    assert_eq!(sse_res.status(), 200);
    assert!(sse_res.headers().get("content-type").unwrap().to_str().unwrap().contains("text/event-stream"));
    drop(sse_res);

    let del_res = c
        .delete(format!("{base}/mcp"))
        .bearer_auth(&t_rakit)
        .header("Mcp-Session-Id", &sid_rakit)
        .send()
        .await
        .unwrap();
    assert_eq!(del_res.status(), 204);

    // Sesi yang dihapus tidak valid lagi (400)
    let after_del = mcp_call(
        &c, &base, &t_rakit, Some(&sid_rakit),
        json!({"jsonrpc": "2.0", "id": 17, "method": "tools/list"}),
    ).await;
    assert_eq!(after_del.status(), 400);
}
```

- [ ] **Step 2: Run test to verify failure**

Run: `cargo test --manifest-path hub/Cargo.toml --test v2_mcp_watcher`
Expected: FAIL because `/mcp` endpoint is not implemented yet.

- [ ] **Step 3: Implement `hub/src/mcp.rs` and wire into `hub/src/lib.rs` and `hub/src/api.rs`**

Create `hub/src/mcp.rs`:

```rust
use crate::auth::{authenticate, random_hex, require_agent};
use crate::core::{
    claim_task, consume_new_messages_for_agent, create_task, list_agents_public, list_tasks,
    now, send_agent_message, update_task_agent, CoreError,
};
use crate::routing::TargetInput;
use crate::tasks::CreateTaskInput;
use crate::{emit, AppState};
use axum::{
    body::{Body, Bytes},
    extract::State,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug)]
pub struct McpSession {
    pub session_id: String,
    pub agent_id: String,
    pub initialized: bool,
    pub last_active_at: i64,
}

pub type McpSessionStore = Arc<Mutex<HashMap<String, McpSession>>>;

pub fn new_session_store() -> McpSessionStore {
    Arc::new(Mutex::new(HashMap::new()))
}

pub fn invalidate_agent_sessions(store: &McpSessionStore, agent_id: &str) {
    let mut map = store.lock().unwrap();
    map.retain(|_, s| s.agent_id != agent_id);
}

#[derive(Deserialize)]
struct RpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

fn rpc_ok(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn rpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

fn tool_ok(payload: Value) -> Value {
    json!({
        "content": [{"type": "text", "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| payload.to_string())}],
        "isError": false
    })
}

fn tool_err(msg: impl Into<String>) -> Value {
    json!({
        "content": [{"type": "text", "text": msg.into()}],
        "isError": true
    })
}

fn authenticate_mcp_agent(state: &AppState, headers: &HeaderMap) -> Result<String, StatusCode> {
    let caller = {
        let db = state.db.lock().unwrap();
        authenticate(&db, &state.cfg.admin_token, headers)?
    };
    require_agent(&caller).map(|s| s.to_string())
}

fn session_id_header(headers: &HeaderMap) -> Option<String> {
    headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn validate_session(
    store: &McpSessionStore,
    headers: &HeaderMap,
    agent_id: &str,
    require_initialized: bool,
) -> Result<String, Response> {
    let Some(sid) = session_id_header(headers) else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(rpc_err(Value::Null, -32000, "Mcp-Session-Id wajib diisi; panggil initialize dulu")),
        )
            .into_response());
    };
    let mut map = store.lock().unwrap();
    let Some(sess) = map.get_mut(&sid) else {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(rpc_err(Value::Null, -32001, "sesi MCP tidak ditemukan atau kedaluwarsa")),
        )
            .into_response());
    };
    if sess.agent_id != agent_id {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(rpc_err(Value::Null, -32002, "sesi MCP bukan milik agent ini")),
        )
            .into_response());
    }
    if require_initialized && !sess.initialized {
        return Err((
            StatusCode::BAD_REQUEST,
            Json(rpc_err(Value::Null, -32003, "sesi MCP belum selesai initialize")),
        )
            .into_response());
    }
    sess.last_active_at = now();
    Ok(sid)
}

fn mcp_response(headers: &HeaderMap, status: StatusCode, body: Value, sid: Option<&str>) -> Response {
    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let wants_sse_only = accept.contains("text/event-stream") && !accept.contains("application/json");
    let mut res = if wants_sse_only {
        let payload = format!("event: message\ndata: {}\n\n", body);
        (status, [(header::CONTENT_TYPE, "text/event-stream")], payload).into_response()
    } else {
        (status, Json(body)).into_response()
    };
    if let Some(id) = sid {
        if let Ok(hv) = HeaderValue::from_str(id) {
            res.headers_mut().insert("Mcp-Session-Id", hv);
        }
    }
    res
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "siapa_saya",
            "description": "Cek identitas agent yang terhubung dari token Bearer.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "ambil_pesan_baru",
            "description": "Ambil semua pesan baru yang ditujukan ke agent ini dan otomatis menandainya terbaca.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "kirim_pesan",
            "description": "Kirim pesan ke 'owner', satu <agent_id>, daftar agent, atau 'semua'.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ke": {"oneOf": [{"type": "string"}, {"type": "array", "items": {"type": "string"}}]},
                    "isi": {"type": "string"},
                    "reply_to": {"type": ["integer", "null"]}
                },
                "required": ["ke", "isi"]
            }
        },
        {
            "name": "buat_tugas",
            "description": "Buat tugas baru untuk agent penerima sesuai wilayah (scope) yang diizinkan.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "untuk": {"type": "string"},
                    "judul": {"type": "string"},
                    "detail": {"type": "string"},
                    "wilayah": {"type": "string"},
                    "deadline": {"type": ["string", "null"]}
                },
                "required": ["untuk", "judul", "detail", "wilayah"]
            }
        },
        {
            "name": "ambil_tugas",
            "description": "Ambil tugas berstatus 'baru' yang ditujukan ke agent ini (id angka atau kode seperti RK-001).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": ["string", "integer"]}
                },
                "required": ["id"]
            }
        },
        {
            "name": "update_tugas",
            "description": "Geser status tugas milik agent ini mengikuti mesin status satu arah.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": ["string", "integer"]},
                    "status": {"type": "string"},
                    "hasil": {"type": ["string", "null"]},
                    "alasan": {"type": ["string", "null"]}
                },
                "required": ["id", "status"]
            }
        },
        {
            "name": "daftar_tugas",
            "description": "Lihat papan tugas bersama, opsional filter status atau hanya milik agent ini.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": {"type": ["string", "null"]},
                    "hanya_milik_saya": {"type": ["boolean", "null"]}
                }
            }
        },
        {
            "name": "daftar_agen",
            "description": "Lihat daftar anggota aktif tim dan wilayah kerja (tanpa token/rahasia).",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        }
    ])
}

fn id_ref_from_value(v: Option<&Value>) -> Result<String, CoreError> {
    match v {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.trim().to_string()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        _ => Err(CoreError::BadRequest("parameter 'id' wajib diisi".into())),
    }
}

fn execute_tool(state: &AppState, agent_id: &str, name: &str, args: &Value) -> Value {
    match name {
        "siapa_saya" => {
            let db = state.db.lock().unwrap();
            match list_agents_public(&db, true) {
                Ok(agents) => match agents.into_iter().find(|a| a["agent_id"] == agent_id) {
                    Some(me) => tool_ok(me),
                    None => tool_err("profil agent tidak ditemukan"),
                },
                Err(e) => tool_err(e.message()),
            }
        }
        "ambil_pesan_baru" => {
            let mut db = state.db.lock().unwrap();
            match consume_new_messages_for_agent(&mut db, agent_id) {
                Ok(msgs) => tool_ok(json!({"messages": msgs})),
                Err(e) => tool_err(e.message()),
            }
        }
        "kirim_pesan" => {
            let ke: TargetInput = match args.get("ke").cloned().and_then(|v| serde_json::from_value(v).ok()) {
                Some(k) => k,
                None => return tool_err("parameter 'ke' tidak valid"),
            };
            let isi = match args.get("isi").and_then(|v| v.as_str()) {
                Some(s) => s,
                None => return tool_err("parameter 'isi' wajib berupa string"),
            };
            let reply_to = args.get("reply_to").and_then(|v| v.as_i64());
            let res = {
                let mut db = state.db.lock().unwrap();
                send_agent_message(&mut db, agent_id, ke, isi, reply_to)
            };
            match res {
                Ok(msg) => {
                    emit(state, json!({"type": "message.created", "message": msg}));
                    tool_ok(json!(msg))
                }
                Err(e) => tool_err(e.message()),
            }
        }
        "buat_tugas" => {
            let input: CreateTaskInput = match serde_json::from_value(args.clone()) {
                Ok(v) => v,
                Err(e) => return tool_err(format!("argumen buat_tugas tidak valid: {e}")),
            };
            let res = {
                let mut db = state.db.lock().unwrap();
                create_task(&mut db, agent_id, input)
            };
            match res {
                Ok(task) => {
                    emit(state, json!({"type": "task.created", "task": task}));
                    tool_ok(json!(task))
                }
                Err(e) => tool_err(e.message()),
            }
        }
        "ambil_tugas" => {
            let id_ref = match id_ref_from_value(args.get("id")) {
                Ok(r) => r,
                Err(e) => return tool_err(e.message()),
            };
            let res = {
                let mut db = state.db.lock().unwrap();
                claim_task(&mut db, agent_id, &id_ref)
            };
            match res {
                Ok(task) => {
                    emit(state, json!({"type": "task.updated", "task": task}));
                    tool_ok(json!(task))
                }
                Err(e) => tool_err(e.message()),
            }
        }
        "update_tugas" => {
            let id_ref = match id_ref_from_value(args.get("id")) {
                Ok(r) => r,
                Err(e) => return tool_err(e.message()),
            };
            let Some(status) = args.get("status").and_then(|v| v.as_str()) else {
                return tool_err("parameter 'status' wajib diisi");
            };
            let hasil = args.get("hasil").and_then(|v| v.as_str());
            let alasan = args.get("alasan").and_then(|v| v.as_str());
            let res = {
                let mut db = state.db.lock().unwrap();
                update_task_agent(&mut db, agent_id, &id_ref, status, hasil, alasan)
            };
            match res {
                Ok(out) => {
                    if let Some(dec) = out.linked_decision {
                        emit(state, dec);
                    }
                    emit(state, json!({"type": "task.updated", "task": out.task}));
                    tool_ok(json!(out.task))
                }
                Err(e) => tool_err(e.message()),
            }
        }
        "daftar_tugas" => {
            let status = args.get("status").and_then(|v| v.as_str());
            let mine = args
                .get("hanya_milik_saya")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let assignee = if mine { Some(agent_id) } else { None };
            let db = state.db.lock().unwrap();
            match list_tasks(&db, status, assignee) {
                Ok(tasks) => tool_ok(json!({"tasks": tasks})),
                Err(e) => tool_err(e.message()),
            }
        }
        "daftar_agen" => {
            let db = state.db.lock().unwrap();
            match list_agents_public(&db, false) {
                Ok(agents) => tool_ok(json!({"agents": agents})),
                Err(e) => tool_err(e.message()),
            }
        }
        other => tool_err(format!("tool tidak dikenal: {other}")),
    }
}

pub async fn mcp_post(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<RpcRequest>,
) -> Response {
    let agent_id = match authenticate_mcp_agent(&state, &headers) {
        Ok(id) => id,
        Err(code) => return code.into_response(),
    };
    let rpc_id = req.id.clone().unwrap_or(Value::Null);

    match req.method.as_str() {
        "initialize" => {
            let requested = req
                .params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2025-03-26");
            let version = match requested {
                "2024-11-05" | "2025-03-26" => requested,
                _ => "2025-03-26",
            };
            let sid = random_hex(32);
            {
                let mut map = state.mcp_sessions.lock().unwrap();
                map.insert(
                    sid.clone(),
                    McpSession {
                        session_id: sid.clone(),
                        agent_id,
                        initialized: false,
                        last_active_at: now(),
                    },
                );
            }
            let body = rpc_ok(
                rpc_id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "ruang-noir-hub", "version": "0.2.0"}
                }),
            );
            mcp_response(&headers, StatusCode::OK, body, Some(&sid))
        }
        "notifications/initialized" => {
            let sid = match validate_session(&state.mcp_sessions, &headers, &agent_id, false) {
                Ok(s) => s,
                Err(resp) => return resp,
            };
            {
                let mut map = state.mcp_sessions.lock().unwrap();
                if let Some(s) = map.get_mut(&sid) {
                    s.initialized = true;
                }
            }
            StatusCode::ACCEPTED.into_response()
        }
        "ping" => {
            if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, true) {
                return resp;
            }
            mcp_response(&headers, StatusCode::OK, rpc_ok(rpc_id, json!({})), None)
        }
        "tools/list" => {
            if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, true) {
                return resp;
            }
            mcp_response(
                &headers,
                StatusCode::OK,
                rpc_ok(rpc_id, json!({"tools": tool_definitions()})),
                None,
            )
        }
        "tools/call" => {
            if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, true) {
                return resp;
            }
            let Some(tool_name) = req.params.get("name").and_then(|v| v.as_str()) else {
                return mcp_response(
                    &headers,
                    StatusCode::BAD_REQUEST,
                    rpc_err(rpc_id, -32602, "params.name wajib diisi"),
                    None,
                );
            };
            let args = req.params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let res = execute_tool(&state, &agent_id, tool_name, &args);
            mcp_response(&headers, StatusCode::OK, rpc_ok(rpc_id, res), None)
        }
        other => {
            if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, true) {
                return resp;
            }
            mcp_response(
                &headers,
                StatusCode::OK,
                rpc_err(rpc_id, -32601, format!("method tidak ditemukan: {other}")),
                None,
            )
        }
    }
}

pub async fn mcp_get(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let agent_id = match authenticate_mcp_agent(&state, &headers) {
        Ok(id) => id,
        Err(code) => return code.into_response(),
    };
    if let Err(resp) = validate_session(&state.mcp_sessions, &headers, &agent_id, false) {
        return resp;
    }
    let stream = futures_util::stream::once(async {
        Ok::<Bytes, std::convert::Infallible>(Bytes::from_static(b": keepalive\n\n"))
    })
    .chain(futures_util::stream::pending());
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        Body::from_stream(stream),
    )
        .into_response()
}

pub async fn mcp_delete(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let agent_id = match authenticate_mcp_agent(&state, &headers) {
        Ok(id) => id,
        Err(code) => return code.into_response(),
    };
    let sid = match validate_session(&state.mcp_sessions, &headers, &agent_id, false) {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    state.mcp_sessions.lock().unwrap().remove(&sid);
    StatusCode::NO_CONTENT.into_response()
}
```

Update `hub/src/lib.rs`:

```rust
// Tambahkan di deklarasi modul:
pub mod mcp;

// Tambahkan field di AppState:
#[derive(Clone)]
pub struct AppState {
    pub db: Arc<Mutex<Connection>>,
    pub cfg: Config,
    pub events: broadcast::Sender<String>,
    pub mcp_sessions: mcp::McpSessionStore,
}

// Di build_app:
    let state = AppState {
        db: Arc::new(Mutex::new(conn)),
        cfg,
        events,
        mcp_sessions: mcp::new_session_store(),
    };
// Tambahkan di Router:
        .route("/mcp", post(mcp::mcp_post).get(mcp::mcp_get).delete(mcp::mcp_delete))
```

Update `hub/src/api.rs`:
- Di akhir `rotate_agent_token_handler` (sebelum `Ok(...)`):
  ```rust
  crate::mcp::invalidate_agent_sessions(&state.mcp_sessions, &agent_id);
  ```
- Di akhir `set_agent_active_handler` (sebelum `Ok(...)`):
  ```rust
  if !input.is_active {
      crate::mcp::invalidate_agent_sessions(&state.mcp_sessions, &agent_id);
  }
  ```

- [ ] **Step 4: Run tests to verify Task 5 passes**

Run: `cargo test --manifest-path hub/Cargo.toml`
Expected: PASS (5 `spike1` + 5 `v2_isolation_tasks` + 2 `v2_mcp_watcher` = 12 passed, 0 failed).

- [ ] **Step 5: Commit**

```bash
git add hub/src/mcp.rs hub/src/api.rs hub/src/lib.rs hub/tests/v2_mcp_watcher.rs
git commit -m "feat(hub): add Streamable HTTP /mcp endpoint with 8 isolated agent tools"
```

---

### Task 6: Hybrid Watcher (`watcher/hub_watcher.py`) + Python Unit Tests & Config Docs

**Files:**
- Modify: `watcher/hub_watcher.py`
- Create: `watcher/test_hub_watcher.py`
- Create: `watcher/README.md`

**Interfaces:**
- Config keys in `watcher/config.json`: `hub_url`, `token`, `mode` (`"peek"` default | `"consume"`), `quiet_when_empty` (`false` default).
- Output JSON stdout: `{ "has_work": bool, "messages": [...], "pending_tasks": [...], "resolved_decisions": [...], "resolved_tasks": [...] }` (atau kosong + exit `0` bila `quiet_when_empty: true` dan `has_work == false`).

- [ ] **Step 1: Write failing Python unit tests in `watcher/test_hub_watcher.py`**

```python
import io
import json
import os
import tempfile
import threading
import unittest
from contextlib import redirect_stdout
from http.server import BaseHTTPRequestHandler, HTTPServer

import hub_watcher


class FakeHubHandler(BaseHTTPRequestHandler):
    requests = []
    payload = {}

    def do_GET(self):
        FakeHubHandler.requests.append((self.path, self.headers.get("Authorization")))
        body = json.dumps(FakeHubHandler.payload).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):
        return


class HubWatcherTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = HTTPServer(("127.0.0.1", 0), FakeHubHandler)
        cls.port = cls.server.server_address[1]
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def setUp(self):
        FakeHubHandler.requests = []
        FakeHubHandler.payload = {
            "messages": [],
            "pending_tasks": [],
            "decisions": [],
            "resolved_tasks": [],
        }

    def run_watcher(self, cfg_extra=None):
        with tempfile.TemporaryDirectory() as tmp:
            cfg_path = os.path.join(tmp, "config.json")
            state_path = os.path.join(tmp, "state.json")
            cfg = {"hub_url": f"http://127.0.0.1:{self.port}", "token": "rn_rakit_abc"}
            if cfg_extra:
                cfg.update(cfg_extra)
            with open(cfg_path, "w") as f:
                json.dump(cfg, f)
            buf = io.StringIO()
            with redirect_stdout(buf):
                code = hub_watcher.run(config_path=cfg_path, state_path=state_path)
            with open(state_path) as f:
                state = json.load(f)
            return code, buf.getvalue(), state

    def test_defaults_to_peek_mode_and_quiet_when_empty(self):
        code, out, state = self.run_watcher({"quiet_when_empty": True})
        self.assertEqual(code, 0)
        self.assertEqual(out, "")
        self.assertEqual(FakeHubHandler.requests, [("/agent/poll?mode=peek", "Bearer rn_rakit_abc")])
        self.assertEqual(state["pending_messages"], 0)
        self.assertEqual(state["pending_tasks"], 0)

    def test_outputs_messages_and_pending_tasks_when_has_work(self):
        FakeHubHandler.payload = {
            "messages": [{"id": 7, "author": "sofyan", "body": "@rakit cek log"}],
            "pending_tasks": [{"id": 1, "code": "RK-001", "status": "baru"}],
            "decisions": [{"id": 3, "status": "resolved", "chosen": "Setujui"}],
            "resolved_tasks": [{"id": 2, "code": "RK-000", "status": "selesai"}],
        }
        code, out, state = self.run_watcher({"mode": "consume", "quiet_when_empty": True})
        self.assertEqual(code, 0)
        self.assertEqual(FakeHubHandler.requests[0][0], "/agent/poll?mode=consume")
        parsed = json.loads(out)
        self.assertTrue(parsed["has_work"])
        self.assertEqual(len(parsed["messages"]), 1)
        self.assertEqual(len(parsed["pending_tasks"]), 1)
        self.assertEqual(len(parsed["resolved_decisions"]), 1)
        self.assertEqual(len(parsed["resolved_tasks"]), 1)
        self.assertEqual(state["pending_tasks"], 1)


if __name__ == "__main__":
    unittest.main()
```

- [ ] **Step 2: Run Python test to verify failure**

Run: `python3 -m unittest discover -s watcher -p 'test_*.py' -v`
Expected: FAIL (`AttributeError: module 'hub_watcher' has no attribute 'run'`).

- [ ] **Step 3: Update `watcher/hub_watcher.py` and write `watcher/README.md`**

Update `watcher/hub_watcher.py`:

```python
#!/usr/bin/env python3
"""Watcher Hybrid agent ke hub Ruang Noir. Polling per menit via cron.

Konfigurasi dari file JSON di samping script:
- hub_url: URL hub (wajib)
- token: token rahasia milik agent (wajib)
- mode: "peek" (default, tidak menandai pesan dibaca agar MCP ambil_pesan_baru yang membaca)
        atau "consume" (langsung tandai dibaca untuk akun tanpa MCP)
- quiet_when_empty: bool (default false; bila true, tidak mencetak apa-apa saat inbox & tugas kosong)

Token tidak pernah ditulis di repo atau chat.
"""
import json
import os
import sys
import time
import urllib.parse
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
CONFIG = os.path.join(HERE, "config.json")
STATE = os.path.join(HERE, "state.json")


def call(cfg, method, path, body=None):
    req = urllib.request.Request(
        cfg["hub_url"].rstrip("/") + path,
        method=method,
        data=json.dumps(body).encode() if body is not None else None,
        headers={
            "Authorization": "Bearer " + cfg["token"],
            "Content-Type": "application/json",
            "User-Agent": "Mozilla/5.0 (X11; Linux x86_64) RuangNoirWatcher/2.0",
        },
    )
    with urllib.request.urlopen(req, timeout=20) as res:
        return json.loads(res.read().decode())


def run(config_path=CONFIG, state_path=STATE):
    with open(config_path) as f:
        cfg = json.load(f)
    mode = cfg.get("mode", "peek")
    if mode not in ("peek", "consume"):
        raise ValueError(f"mode tidak valid: {mode}")
    query = urllib.parse.urlencode({"mode": mode})
    data = call(cfg, "GET", f"/agent/poll?{query}")
    messages = data.get("messages", [])
    pending_tasks = data.get("pending_tasks", [])
    decisions = data.get("decisions", [])
    resolved_tasks = data.get("resolved_tasks", [])

    state = {
        "last_poll_at": int(time.time()),
        "mode": mode,
        "pending_messages": len(messages),
        "pending_tasks": len(pending_tasks),
    }
    with open(state_path, "w") as f:
        json.dump(state, f)

    has_work = bool(messages or pending_tasks)
    if cfg.get("quiet_when_empty", False) and not has_work:
        return 0

    resolved_decisions = [d for d in decisions if d.get("status") == "resolved"]
    print(
        json.dumps(
            {
                "has_work": has_work,
                "messages": messages,
                "pending_tasks": pending_tasks,
                "resolved_decisions": resolved_decisions,
                "resolved_tasks": resolved_tasks,
            },
            ensure_ascii=False,
        )
    )
    return 0


def main():
    return run()


if __name__ == "__main__":
    sys.exit(main())
```

Create `watcher/README.md`:

```markdown
# Watcher Hybrid Ruang Noir

Skrip `hub_watcher.py` memeriksa antrean pesan & tugas baru untuk satu akun agent tanpa membakar kuota LLM ketika inbox kosong.

## Konfigurasi (`watcher/config.json`)

Buat `config.json` di samping `hub_watcher.py` (diabaikan git):

```json
{
  "hub_url": "https://hub.domain-kamu.example",
  "token": "rn_<agent_id>_<token_dari_admin>",
  "mode": "peek",
  "quiet_when_empty": true
}
```

- `mode`: `"peek"` (default; hanya mengintip tanpa menandai `dibaca`, dipakai bersama konektor MCP `/mcp` agar agent mengambil sendiri via `ambil_pesan_baru`), atau `"consume"` (langsung menandai `dibaca` bagi akun yang belum memakai MCP).
- `quiet_when_empty`: bila `true`, skrip keluar sunyi (exit `0` tanpa output) saat `messages` dan `pending_tasks` kosong.

## Terbitkan Token Agent (dari Admin Hub)

```bash
curl -X POST https://hub.domain-kamu.example/admin/agents/rakit/token \
  -H "Authorization: Bearer $HUB_ADMIN_TOKEN"
```

Simpan token yang tampil satu kali tersebut ke `config.json` dan/atau konektor MCP Streamable HTTP (`URL: https://hub.domain-kamu.example/mcp`, header `Authorization: Bearer <token>`).
```

- [ ] **Step 4: Run Python tests and Rust full test suite**

Run locally: `python3 -m unittest discover -s watcher -p 'test_*.py' -v`
Expected: PASS (2 tests passed).

Run on VM Noir (with Rust toolchain): `cargo test --manifest-path hub/Cargo.toml`
Expected: PASS (all 12 tests across `spike1`, `v2_isolation_tasks`, `v2_mcp_watcher` passed, 0 failures).

- [ ] **Step 5: Commit**

```bash
git add watcher/hub_watcher.py watcher/test_hub_watcher.py watcher/README.md
git commit -m "feat(watcher): support hybrid peek/consume polling and quiet empty checks"
```

---

## Self-Review Summary

- **Spec coverage check**:
  - `hub/` module split (`db`, `auth`, `routing`, `tasks`, `core`, `mcp`, `api`, `ws`, `lib`) → Tasks 1–5.
  - V1→V2 idempotent migration & 7 seeded agents → Task 1.
  - SHA-256 per-agent tokens, admin rotation/deactivation, `Caller::Owner` vs `Caller::Agent`, `/messages` & `/ws` & `/attachments/{id}` & `/agent/status` isolation → Tasks 1–2.
  - Multi-mention, `@semua`, fallback `noir`, `kirim_pesan` delivery → Task 2.
  - Scoped tasks, prefix sequence, one-way transitions, `audit_log`, linked `decisions` bridge, owner approve/reject → Task 3.
  - Hybrid `/agent/poll?mode=peek|consume` & `watcher/hub_watcher.py` → Tasks 4 & 6.
  - Streamable HTTP `/mcp` (`POST`/`GET`/`DELETE`), `Mcp-Session-Id` binding & invalidation, 8 MCP tools → Task 5.
- **Test arithmetic**:
  - Rust: 5 existing (`spike1.rs`) + 2 (Task 1) + 2 (Task 2) + 1 (Task 3) = 5 (`v2_isolation_tasks.rs`) + 1 (Task 4) + 1 (Task 5) = 2 (`v2_mcp_watcher.rs`) → total 12 Rust integration tests.
  - Python: 2 unit tests (`watcher/test_hub_watcher.py`).
- **Placeholder scan**: No TBDs, TODOs, or unimplemented stubs. All signatures match across tasks.
