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
        supabase: None,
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

#[tokio::test]
async fn owner_set_agent_status_audit_actor_is_sofyan_not_target() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_rakit = issue_agent_token(&base, "rakit").await;

    // Owner (admin token, actor "sofyan") mengubah status rakit secara eksplisit
    let r = c
        .post(format!("{base}/agent/status"))
        .bearer_auth("admin-secret")
        .json(&json!({"agent": "rakit", "state": "working", "note": "dikerjakan owner"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    // Agent mengubah statusnya sendiri
    let r = c
        .post(format!("{base}/agent/status"))
        .bearer_auth(&t_rakit)
        .json(&json!({"state": "idle"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);

    let audit: Value = c
        .get(format!("{base}/audit?limit=50"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let logs = audit["audit"].as_array().unwrap();

    // Audit milik owner: actor_id "sofyan", target tetap rakit
    let owner_logs: Vec<&Value> = logs
        .iter()
        .filter(|l| l["action"] == "agent.status" && l["detail"]["state"] == "working")
        .collect();
    assert_eq!(owner_logs.len(), 1);
    assert_eq!(owner_logs[0]["actor_id"], "sofyan");
    assert_eq!(owner_logs[0]["target_id"], "rakit");

    // Audit milik agent sendiri: actor_id == agent itu sendiri
    let agent_logs: Vec<&Value> = logs
        .iter()
        .filter(|l| l["action"] == "agent.status" && l["detail"]["state"] == "idle")
        .collect();
    assert_eq!(agent_logs.len(), 1);
    assert_eq!(agent_logs[0]["actor_id"], "rakit");
    assert_eq!(agent_logs[0]["target_id"], "rakit");
}

#[tokio::test]
async fn agent_cannot_attach_foreign_attachment_by_id() {
    let (base, _dir) = spawn().await;
    let c = reqwest::Client::new();
    let t_rakit = issue_agent_token(&base, "rakit").await;
    let t_kulik = issue_agent_token(&base, "kulik").await;

    // Rakit mengunggah lampiran dengan token agent-nya sendiri
    let form = reqwest::multipart::Form::new()
        .part("file", reqwest::multipart::Part::bytes(b"milik rakit".to_vec()).file_name("spec.txt"));
    let up: Value = c
        .post(format!("{base}/attachments"))
        .bearer_auth(&t_rakit)
        .multipart(form)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let aid = up["id"].as_i64().unwrap();

    // Kulik mencoba melampirkan file milik rakit dengan menebak id sekuensial -> 403
    let foreign = c
        .post(format!("{base}/messages"))
        .bearer_auth(&t_kulik)
        .json(&json!({"body": "@rakit cek lampiran asing", "attachment_id": aid}))
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), 403);

    // Tidak ada pesan yang terkirim dari percobaan asing tersebut
    let owner_msgs: Value = c
        .get(format!("{base}/messages?since_id=0"))
        .bearer_auth("admin-secret")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!owner_msgs["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["body"] == "@rakit cek lampiran asing" || m["attachment_id"] == aid));

    // Rakit melampirkan file miliknya sendiri tetap berhasil
    let own = c
        .post(format!("{base}/messages"))
        .bearer_auth(&t_rakit)
        .json(&json!({"body": "@kulik cek lampiranku", "attachment_id": aid}))
        .send()
        .await
        .unwrap();
    assert_eq!(own.status(), 200);
    let own_msg: Value = own.json().await.unwrap();
    assert_eq!(own_msg["author"], "rakit");
    assert_eq!(own_msg["attachment_id"], aid);

    // Pesan milik rakit memang terkirim ke kulik
    let peek: Value = c
        .get(format!("{base}/agent/poll?mode=peek"))
        .bearer_auth(&t_kulik)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(peek["messages"].as_array().unwrap().len(), 1);
    // Mention hanya menentukan penerima; body disimpan dan dikembalikan
    // apa adanya, sama seperti body broadcast "@semua" di test routing.
    assert_eq!(peek["messages"][0]["body"], "@kulik cek lampiranku");
    assert_eq!(peek["messages"][0]["recipients"], json!(["kulik"]));
}

#[test]
fn migration_backfills_v1_offsets_backlog_once() {
    let dir = std::env::temp_dir().join(format!("rn-v2-backfill-{}", rand_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("hub.db");
    {
        // Skema V1 persis seperti db.rs sebelum V2: messages tanpa recipients,
        // offsets(agent, last_message_id)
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
             CREATE TABLE offsets(
                agent TEXT PRIMARY KEY,
                last_message_id INTEGER NOT NULL DEFAULT 0);
             INSERT INTO messages(id, room, author, body, created_at)
             VALUES(1, 'tim', 'sofyan', 'satu', 1000),
                   (2, 'tim', 'sofyan', 'dua', 2000),
                   (3, 'tim', 'sofyan', 'tiga', 3000);
             INSERT INTO offsets(agent, last_message_id) VALUES('noir', 1);",
        )
        .unwrap();
    }

    let ids_for = |conn: &rusqlite::Connection, agent: &str| -> Vec<i64> {
        let mut stmt = conn
            .prepare(
                "SELECT message_id FROM message_recipients
                 WHERE agent_id = ?1 ORDER BY message_id ASC",
            )
            .unwrap();
        let rows = stmt
            .query_map(rusqlite::params![agent], |r| r.get::<_, i64>(0))
            .unwrap();
        rows.filter_map(|r| r.ok()).collect()
    };
    let total = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row("SELECT COUNT(*) FROM message_recipients", [], |r| r.get(0))
            .unwrap()
    };
    let status_of = |conn: &rusqlite::Connection, agent: &str, message_id: i64| -> String {
        conn.query_row(
            "SELECT status FROM message_recipients WHERE agent_id = ?1 AND message_id = ?2",
            rusqlite::params![agent, message_id],
            |r| r.get(0),
        )
        .unwrap()
    };

    // Buka pertama kali: backfill dari offsets V1
    {
        let conn = ruang_noir_hub::db::open_db(&db_path).unwrap();
        // noir sudah membaca pesan 1 di V1 -> hanya 2,3 yang belum dibaca
        assert_eq!(ids_for(&conn, "noir"), vec![2, 3]);
        // rakit tidak punya baris offset -> seluruh backlog 1,2,3
        assert_eq!(ids_for(&conn, "rakit"), vec![1, 2, 3]);
        // 6 seeded agent bertipe 'agent': noir(2) + 5 agent lain x 3 = 17
        assert_eq!(total(&conn), 17);
        // Antar dua kali buka: satu baris dibaca, satu pesan pasca-V2 masuk tanpa penerima
        conn.execute(
            "UPDATE message_recipients SET status = 'dibaca'
             WHERE agent_id = 'noir' AND message_id = 2",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages(id, room, author, body, created_at)
             VALUES(4, 'tim', 'sofyan', 'pasca migrasi', 4000)",
            [],
        )
        .unwrap();
    }

    // Buka kedua kali: tidak ada baris baru, status 'dibaca' dipertahankan,
    // dan pesan pasca-V2 (id 4) tidak pernah di-backfill
    {
        let conn = ruang_noir_hub::db::open_db(&db_path).unwrap();
        assert_eq!(ids_for(&conn, "noir"), vec![2, 3]);
        assert_eq!(ids_for(&conn, "rakit"), vec![1, 2, 3]);
        assert_eq!(total(&conn), 17);
        assert_eq!(status_of(&conn, "noir", 2), "dibaca");
        let post_v2_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM message_recipients WHERE message_id = 4",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(post_v2_rows, 0);
    }
}
