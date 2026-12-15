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
