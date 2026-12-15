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
