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
